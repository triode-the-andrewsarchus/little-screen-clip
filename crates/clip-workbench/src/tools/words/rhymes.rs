use rusqlite::{Connection, OptionalExtension, Result};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(in crate::tools) struct Rhymes {
    pub ipa: String,
    pub rime: String,
    pub homophones: Vec<String>,
    pub syllables: i64,
    pub perfect: Vec<String>,
    pub near: Vec<String>,
}

struct Sound {
    rime: String,
    nucleus: String,
    coda: String,
    count: i64,
}

fn sound(db: &Connection, word: &str) -> Result<Option<Sound>> {
    db.query_row(
        "SELECT rime,nucleus,coda,num_sylls FROM word_rimes WHERE word=?1",
        [word],
        |r| {
            Ok(Sound {
                rime: r.get(0)?,
                nucleus: r.get(1)?,
                coda: r.get(2)?,
                count: r.get(3)?,
            })
        },
    )
    .optional()
}

pub(super) fn lookup(
    cmu: &Connection,
    local: Option<&Connection>,
    word: &str,
    known: &HashSet<String>,
) -> Result<Rhymes> {
    let mut result = Rhymes::default();
    if let Some((ipa, rime)) = cmu
        .query_row(
            "SELECT ipa,rime FROM word_rimes WHERE word=?1",
            [word],
            |row| Ok((row.get::<_, String>(0)?, row.get(1)?)),
        )
        .optional()?
    {
        result.homophones = cmu
            .prepare("SELECT word FROM word_rimes WHERE ipa=?1 AND word!=?2 ORDER BY word")?
            .query_map([ipa.as_str(), word], |r| r.get(0))?
            .collect::<Result<_>>()?;
        result.ipa = ipa;
        result.rime = rime;
    }
    // Rime encodings differ between Prosodic and CMUdict. Match within one index.
    let (db, key) = if let Some(db) = local
        && let Some(key) = sound(db, word)?
    {
        (db, key)
    } else if let Some(key) = sound(cmu, word)? {
        (cmu, key)
    } else {
        return Ok(result);
    };
    result.syllables = key.count;
    [result.perfect, result.near] = matches(db, word, &key, known)?;
    for list in [&mut result.perfect, &mut result.near] {
        list.retain(|w| !result.homophones.contains(w));
    }
    Ok(result)
}

impl Sound {
    fn distance(
        &self,
        row: &rusqlite::Row<'_>,
        candidate: &str,
        similar: &HashMap<String, u64>,
    ) -> Result<Option<u64>> {
        if row.get::<_, String>(1)? == self.rime {
            return Ok(Some(0));
        }
        let coda: String = row.get(2)?;
        if self.coda.is_empty() {
            let nucleus = row.get::<_, String>(4)?;
            // For an open syllable, favor a shared vowel plus a light final
            // consonant or a neighboring vowel without an ending consonant.
            if coda.is_empty() {
                let cost = vowel_distance(&self.nucleus, &nucleus);
                return Ok((cost <= 5).then_some(cost));
            }
            return Ok((nucleus == self.nucleus && coda.chars().count() == 1).then_some(3));
        }
        if coda == self.coda && candidate.chars().count() >= 3 {
            return Ok(Some(vowel_distance(
                &self.nucleus,
                &row.get::<_, String>(4)?,
            )));
        }
        Ok(similar.get(&coda).copied())
    }
}

fn matches(
    db: &Connection,
    word: &str,
    key: &Sound,
    known: &HashSet<String>,
) -> Result<[Vec<String>; 2]> {
    let similar = get_similar_codas(&key.coda);
    let mut groups = [Vec::new(), Vec::new()];
    let mut stmt = db.prepare(
        "SELECT word,rime,coda,num_sylls,nucleus FROM word_rimes
        WHERE rime=?1 OR coda=?2 OR nucleus=?3 LIMIT 50000",
    )?;
    let mut rows = stmt.query((&key.rime, &key.coda, &key.nucleus))?;
    while let Some(row) = rows.next()? {
        let candidate: String = row.get(0)?;
        if candidate == word {
            continue;
        }
        let Some(distance) = key.distance(row, &candidate, &similar)? else {
            continue;
        };
        let syllables = key.count.abs_diff(row.get(3)?);
        // Keep the perfect-rhyme order. For near ties, favor a similar rhythm.
        let near = distance != 0;
        let score = if near { distance + syllables.min(3) } else { 0 };
        groups[usize::from(near)].push((
            score,
            !known.contains(&candidate),
            syllables,
            candidate.len(),
            candidate,
        ));
    }
    Ok(groups.map(|mut group| {
        group.sort_unstable();
        group.into_iter().map(|(_, _, _, _, w)| w).collect()
    }))
}

// Approximate English vowel neighborhoods. Each row groups similar vowels
// or diphthongs with a shared glide. Keep unfamiliar sequences in the list.
fn vowel_distance(left: &str, right: &str) -> u64 {
    const NEIGHBORS: &[&[&str]] = &[
        &["iː", "ɪ", "eɪ"],
        &["ɪ", "ɛ"],
        &["eɪ", "ɛ"],
        &["ɛ", "æ"],
        &["æ", "ʌ", "ɑ"],
        &["ʌ", "ə", "ɝ", "ɛː", "ɚ"],
        &["ɑ", "ɔ", "ɔː"],
        &["oʊ", "ɔ", "ɔː", "ʊ"],
        &["ʊ", "uː", "oʊ"],
        &["aɪ", "eɪ", "ɔɪ"],
        &["aɪ", "aʊ"],
        &["aʊ", "oʊ"],
    ];
    let has_glide = |v: &str| v.starts_with(['j', 'w']);
    let glide = u64::from(has_glide(left) != has_glide(right));
    let a = left.trim_start_matches(['j', 'w']);
    let b = right.trim_start_matches(['j', 'w']);
    if a == b {
        return 2;
    }
    if NEIGHBORS
        .iter()
        .any(|group| group.contains(&a) && group.contains(&b))
    {
        return 4 + glide;
    }
    if NEIGHBORS
        .iter()
        .filter(|group| group.contains(&a))
        .any(|group| {
            NEIGHBORS
                .iter()
                .any(|other| other.contains(&b) && group.iter().any(|v| other.contains(v)))
        })
    {
        return 6 + glide;
    }
    8 + glide
}

// Correspondences from good-dict-rs, including voiced pairs and cluster reductions.
fn get_similar_codas(coda: &str) -> HashMap<String, u64> {
    let mut res = HashMap::new();
    // Lowest cost for voicing, then similar articulation, then cluster edits.
    let substitutions = [
        ("t", "d", 1),
        ("d", "t", 1),
        ("s", "z", 1),
        ("z", "s", 1),
        ("p", "b", 1),
        ("b", "p", 1),
        ("k", "ɡ", 1),
        ("ɡ", "k", 1),
        ("f", "v", 1),
        ("v", "f", 1),
        ("ʃ", "ʧ", 2),
        ("ʧ", "ʃ", 2),
        ("ʃ", "s", 2),
        ("s", "ʃ", 2),
        ("ʃ", "st", 3),
        ("ʃ", "sp", 3),
        ("nʧən", "nʃən", 2),
        ("nʃən", "nʧən", 2),
        ("ʧən", "ʃən", 2),
        ("ʃən", "ʧən", 2),
        ("m", "n", 2),
        ("n", "m", 2),
        ("n", "ŋ", 2),
        ("ŋ", "n", 2),
        ("m", "nd", 3),
        ("m", "nt", 3),
        ("rt", "rd", 2),
        ("rd", "rt", 2),
        ("rt", "rn", 2),
        ("rd", "rn", 2),
        ("st", "s", 3),
        ("s", "st", 3),
        ("nd", "nt", 2),
        ("nt", "nd", 2),
        ("nd", "n", 3),
        ("nt", "n", 3),
        ("ld", "lt", 2),
        ("lt", "ld", 2),
        ("ld", "l", 3),
        ("mp", "m", 3),
        ("mb", "m", 3),
        ("ʤɪk", "tɪk", 2),
        ("ʤɪk", "sɪk", 2),
        ("ʤɪk", "k", 3),
    ];
    for (src, dst, cost) in substitutions {
        if let Some(prefix) = coda.strip_suffix(src) {
            res.insert(format!("{prefix}{dst}"), cost);
        }
        if coda.contains(src) {
            let changed = coda.replace(src, dst);
            res.entry(changed)
                .or_insert(cost * coda.matches(src).count() as u64);
        }
    }
    if let Some(reduced) = coda.strip_suffix(['s', 'z', 'd', 't'])
        && !reduced.is_empty()
    {
        res.entry(reduced.into()).or_insert(3);
    }
    res
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn near_rhymes_prioritize_sound_over_spelling_and_dictionary_membership() {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE word_rimes(word,rime,nucleus,coda,num_sylls);
      INSERT INTO word_rimes VALUES ('cat','æt','æ','t',1), ('hat','æt','æ','t',1),
      ('bad','æd','æ','d',1), ('attract','ækt','æ','kt',2),
      ('boot','uːt','uː','t',1),('let','ɛt','ɛ','t',1),('regret','ɛt','ɛ','t',2);",
        )
        .unwrap();
        let key = sound(&db, "cat").unwrap().unwrap();
        let [perfect, near] = matches(&db, "cat", &key, &HashSet::from(["boot".into()])).unwrap();
        assert_eq!(perfect, ["hat"]);
        assert_eq!(near, ["bad", "let", "regret", "boot"]);
    }
}
