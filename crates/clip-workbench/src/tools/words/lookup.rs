use super::rhymes::{self, Rhymes};
use little_clip_core::{file_source::read_file_snapshot_with_source, sqlite_snapshot};
use rusqlite::{Connection, Result, Row};
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    env,
    path::PathBuf,
    time::{Duration, Instant},
};

#[derive(Default)]
pub(in crate::tools) struct Entry {
    pub pos: String,
    pub pronunciation: String,
    pub origin: String,
    pub definitions: Vec<String>,
    pub quotes: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Default)]
pub(in crate::tools) struct Page {
    pub word: String,
    pub webster: Vec<Entry>,
    pub modern: Vec<Entry>,
    pub contexts: HashMap<String, String>,
    pub synonyms: Vec<String>,
    pub related: Vec<String>,
    pub opposites: Vec<String>,
    pub suggestions: Vec<String>,
    pub sounds: Rhymes,
    pub warning: Option<String>,
}

pub(in crate::tools) struct Dictionary {
    bundled: Connection,
    local: Option<Connection>,
    warning: Option<String>,
    known: HashSet<String>,
}

fn snapshot(data: &[u8]) -> Result<Connection> {
    let mut db = sqlite_snapshot::open(data, 1 << 20)?;
    sqlite_snapshot::authorize_reads(&mut db)?;
    renew(&mut db)?;
    Ok(db)
}

fn renew(db: &mut Connection) -> Result<()> {
    let deadline = Instant::now() + Duration::from_secs(4);
    db.progress_handler(10000, Some(move || Instant::now() >= deadline))
}

fn local_path() -> Option<PathBuf> {
    let root = env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .or_else(|| env::var_os("HOME").map(|p| PathBuf::from(p).join(".local/share")))?;
    Some(root.join("good-dict/webster1913.db"))
}

fn headwords(db: &Connection, sql: &str) -> Result<HashSet<String>> {
    db.prepare(sql)?.query_map([], |r| r.get(0))?.collect()
}

/// All dictionary-backed tabs share one snapshot. The lock is only acquired on workers.
pub(in crate::tools) fn with_dictionary<T>(
    cancel: &std::sync::atomic::AtomicBool,
    refresh: bool,
    work: impl FnOnce(&mut Dictionary) -> Result<T, String>,
) -> Result<T, String> {
    use std::sync::{Mutex, atomic::Ordering};
    static CACHE: Mutex<Option<Dictionary>> = Mutex::new(None);
    let mut guard = CACHE.lock().map_err(|_| "Dictionary worker interrupted")?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled".into());
    }
    if refresh || guard.is_none() {
        *guard = Some(Dictionary::open()?);
    }
    work(guard.as_mut().unwrap())
}
impl Dictionary {
    pub(in crate::tools) fn headwords(&self) -> &HashSet<String> {
        &self.known
    }
    pub(in crate::tools) fn pronunciation(
        &mut self,
        word: &str,
    ) -> Result<(String, String, Vec<String>)> {
        renew(&mut self.bundled)?;
        let mut stmt = self
            .bundled
            .prepare("SELECT ipa, rime FROM word_rimes WHERE word=?1")?;
        let (ipa, rime): (String, String) =
            stmt.query_row([word], |r| Ok((r.get(0)?, r.get(1)?)))?;
        let mut stmt = self.bundled.prepare(
            "SELECT word FROM word_rimes WHERE ipa=?1 AND word!=?2 ORDER BY word LIMIT 100",
        )?;
        let same = stmt
            .query_map([&ipa, word], |r| r.get(0))?
            .collect::<Result<Vec<_>>>()?;
        Ok((ipa, rime, same))
    }

    pub fn open() -> Result<Self, String> {
        let mut dict = Self::bundled()?;
        if let Some(path) = local_path()
            && let Err(error) = dict.add_webster(&path)
        {
            dict.warning = Some(format!(
                "Optional Webster index unavailable at {} ({error})",
                path.display()
            ));
        }
        Ok(dict)
    }

    fn bundled() -> Result<Self, String> {
        let bytes =
            zstd::decode_all(include_bytes!("../../../assets/words/words.db.zst").as_slice())
                .map_err(|e| e.to_string())?;
        let bundled = snapshot(&bytes).map_err(|e| e.to_string())?;
        drop(bytes);
        let known = headwords(&bundled, "SELECT word FROM lemmas").map_err(|e| e.to_string())?;
        Ok(Self {
            bundled,
            known,
            local: None,
            warning: None,
        })
    }

    fn add_webster(&mut self, path: &std::path::Path) -> Result<(), Box<dyn std::error::Error>> {
        let (bytes, _) = read_file_snapshot_with_source(path, 128 << 20)?;
        let db = snapshot(&bytes)?;
        self.known
            .extend(headwords(&db, "SELECT word FROM entries LIMIT 300000")?);
        self.local = Some(db);
        Ok(())
    }

    pub fn search(&mut self, word: &str) -> Result<Page> {
        renew(&mut self.bundled)?;
        let mut page = Page {
            word: word.into(),
            warning: self.warning.clone(),
            ..Page::default()
        };
        if let Some(local) = &mut self.local {
            renew(local)?;
            if let Err(e) = webster(local, &mut page) {
                page = Page {
                    word: word.into(),
                    warning: Some(format!("Could not read Webster entries ({e})")),
                    ..Page::default()
                };
            }
        }
        modern(&self.bundled, &mut page)?;
        page.sounds = rhymes::lookup(&self.bundled, self.local.as_ref(), word, &self.known)
            .or_else(|_| rhymes::lookup(&self.bundled, None, word, &self.known))?;
        if page.modern.is_empty() && page.webster.is_empty() {
            page.suggestions = self.suggest(word);
        }
        Ok(page)
    }

    fn suggest(&self, word: &str) -> Vec<String> {
        let mut candidates = Vec::new();
        let limit = (word.chars().count() / 3 + 1).min(3);
        for candidate in &self.known {
            if candidate.len().abs_diff(word.len()) > limit {
                continue;
            }
            let distance = strsim::levenshtein(word, candidate);
            if distance <= limit {
                candidates.push((distance, strsim::jaro_winkler(word, candidate), candidate));
            }
        }
        candidates.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.total_cmp(&a.1))
                .then_with(|| a.2.cmp(b.2))
        });
        candidates
            .into_iter()
            .take(6)
            .map(|(_, _, w)| w.clone())
            .collect()
    }
}

fn text(row: &Row<'_>, column: usize) -> Result<String> {
    Ok(row.get::<_, Option<String>>(column)?.unwrap_or_default())
}

fn modern(db: &Connection, page: &mut Page) -> Result<()> {
    let mut stmt = db.prepare(
        "SELECT m.pos,m.gloss,m.synonyms,m.similar,m.opposites
        FROM lemmas l JOIN meanings m ON m.id=l.sense
        WHERE l.word=?1 ORDER BY l.rowid LIMIT 150",
    )?;
    let mut rows = stmt.query([&page.word])?;
    let mut seen = HashSet::from([page.word.clone()]);
    while let Some(row) = rows.next()? {
        let pos: String = row.get(0)?;
        if page.modern.last().is_none_or(|e| e.pos != pos) {
            page.modern.push(Entry {
                pos,
                ..Entry::default()
            });
        }
        let entry = page.modern.last_mut().unwrap();
        let gloss: String = row.get(1)?;
        let context = format!("{} · {}", entry.pos, gloss);
        entry.definitions.push(gloss);
        for (i, group) in [&mut page.synonyms, &mut page.related, &mut page.opposites]
            .into_iter()
            .enumerate()
        {
            for w in text(row, i + 2)?.split('|').filter(|s| !s.is_empty()) {
                page.contexts
                    .entry(w.to_lowercase())
                    .or_insert_with(|| context.clone());
                group.push(w.to_string());
            }
        }
    }
    for group in [&mut page.synonyms, &mut page.opposites, &mut page.related] {
        group.retain(|w| seen.insert(w.to_lowercase()));
    }
    Ok(())
}

fn webster(db: &Connection, page: &mut Page) -> Result<()> {
    let mut entries = BTreeMap::new();
    let mut stmt = db.prepare(
        "SELECT id,pos,pronunciation,etymology,body FROM entries WHERE word=?1 LIMIT 64",
    )?;
    let mut rows = stmt.query([&page.word])?;
    while let Some(row) = rows.next()? {
        entries.insert(
            row.get::<_, i64>(0)?,
            (
                Entry {
                    pos: text(row, 1)?,
                    pronunciation: text(row, 2)?,
                    origin: text(row, 3)?,
                    ..Entry::default()
                },
                text(row, 4)?,
            ),
        );
    }
    if entries.is_empty() {
        return Ok(());
    }
    enrich(db, page, &mut entries)?;
    for (mut entry, body) in entries.into_values() {
        if entry.definitions.is_empty() {
            entry.definitions.push(body)
        }
        page.webster.push(entry);
    }
    Ok(())
}

fn enrich(
    db: &Connection,
    page: &mut Page,
    entries: &mut BTreeMap<i64, (Entry, String)>,
) -> Result<()> {
    // Scan each unindexed child table once even for words with many homographs.
    for (table, columns) in [
        ("senses", "c.definition"),
        ("quotes", "c.text,c.author"),
        ("synonyms", "c.text"),
    ] {
        let sql = format!(
            "SELECT c.entry_id,{columns} FROM {table} c JOIN entries e ON e.id=c.entry_id WHERE e.word=?1 ORDER BY c.id LIMIT 512"
        );
        let mut stmt = db.prepare(&sql)?;
        let mut rows = stmt.query([&page.word])?;
        while let Some(r) = rows.next()? {
            let Some((entry, _)) = entries.get_mut(&r.get::<_, i64>(0)?) else {
                continue;
            };
            let value = text(r, 1)?;
            match table {
                "senses" => entry.definitions.push(value),
                "quotes" => {
                    let author = text(r, 2)?;
                    entry.quotes.push(if author.is_empty() {
                        format!("“{value}”")
                    } else {
                        format!("“{value}”  — {author}")
                    });
                }
                _ => synonyms(page, entry, &value),
            }
        }
    }
    Ok(())
}

fn synonyms(page: &mut Page, entry: &mut Entry, line: &str) {
    let Some(rest) = ["Syn.", "Syn --", "Syn:"]
        .iter()
        .find_map(|s| line.strip_prefix(s))
    else {
        entry.notes.push(line.into());
        return;
    };
    let rest = rest.trim_start_matches([' ', '-']);
    let (words, note) = rest.split_once('.').unwrap_or((rest, ""));
    for word in words
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some(target) = word.strip_prefix("See ") {
            page.related.push(target.into());
        } else {
            page.synonyms.push(word.to_lowercase());
        }
    }
    if !note.trim().is_empty() {
        entry.notes.push(note.trim().into());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standalone_data_covers_meanings_spelling_and_sounds() {
        let mut db = Dictionary::bundled().unwrap();
        let happy = db.search("happy").unwrap();
        assert!(!happy.modern.is_empty());
        assert!(happy.synonyms.iter().any(|s| s == "glad"));
        assert!(happy.opposites.iter().any(|s| s == "unhappy"));
        assert!(happy.contexts["glad"].starts_with("adj · "));
        assert_eq!(happy.sounds.syllables, 2);
        assert!(happy.sounds.perfect.iter().any(|s| s == "snappy"));
        assert!(!happy.sounds.near.is_empty());
        assert!(!happy.synonyms.contains(&happy.word));
        assert!(!happy.sounds.perfect.contains(&happy.word));
        assert!(!db.search("ice cream").unwrap().modern.is_empty());
        assert_eq!(db.search("happzy").unwrap().suggestions[0], "happy");
    }

    #[test]
    fn local_senses_quotes_and_usage_stay_with_their_entry() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch("
        CREATE TABLE entries(id,word,pos,pronunciation,etymology,body);
        INSERT INTO entries VALUES (1,'flash','v.',NULL,'origin','body'),(2,'flash','n.',NULL,NULL,'a burst');
        CREATE TABLE senses(id,entry_id,definition);
        INSERT INTO senses VALUES(1,1,'to shine');
        CREATE TABLE quotes(id,entry_id,text,author);
        INSERT INTO quotes VALUES(1,2,'in a flash','Author');
        CREATE TABLE synonyms(id,entry_id,text);
        INSERT INTO synonyms VALUES(1,1,'Syn. -- Gleam, Glitter. See light.'),(2,1,'Usage note.');
        ").unwrap();
        let mut page = Page {
            word: "flash".into(),
            ..Page::default()
        };
        webster(&db, &mut page).unwrap();
        assert_eq!(page.webster[0].definitions, ["to shine"]);
        assert_eq!(page.webster[1].definitions, ["a burst"]);
        assert_eq!(page.webster[1].quotes, ["“in a flash”  — Author"]);
        assert_eq!(page.synonyms, ["gleam", "glitter"]);
        assert_eq!(page.webster[0].notes, ["See light.", "Usage note."]);
    }
}
