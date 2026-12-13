use rusqlite::{Connection, OptionalExtension, Result};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Rhymes {
    pub ipa: String,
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
    let mut result = Rhymes {
        ipa: cmu
            .query_row("SELECT ipa FROM word_rimes WHERE word=?1", [word], |r| {
                r.get(0)
            })
            .optional()?
            .unwrap_or_default(),
        ..Rhymes::default()
    };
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
    let [perfect, assonance, slant] = matches(db, word, &key, known)?;
    result.perfect = perfect;
    let mut a = assonance.into_iter();
    let mut b = slant.into_iter();
    while a.len() + b.len() > 0 {
        result.near.extend(a.next());
        result.near.extend(b.next());
    }
    Ok(result)
}

fn matches(
    db: &Connection,
    word: &str,
    key: &Sound,
    known: &HashSet<String>,
) -> Result<[Vec<String>; 3]> {
    let similar = get_similar_codas(&key.coda);
    let mut groups = [Vec::new(), Vec::new(), Vec::new()];
    let mut stmt=db.prepare("SELECT word,rime,coda,num_sylls FROM word_rimes WHERE rime=?1 OR coda=?2 OR nucleus=?3 LIMIT 50000")?;
    let mut rows = stmt.query((&key.rime, &key.coda, &key.nucleus))?;
    while let Some(row) = rows.next()? {
        let candidate: String = row.get(0)?;
        if candidate == word {
            continue;
        }
        let coda: String = row.get(2)?;
        let group = if row.get::<_, String>(1)? == key.rime {
            0
        } else if coda == key.coda && !coda.is_empty() && candidate.len() >= 3 {
            2
        } else if similar.contains(&coda) {
            1
        } else {
            continue;
        };
        groups[group].push((
            !known.contains(&candidate),
            key.count.abs_diff(row.get(3)?),
            candidate.len(),
            candidate,
        ));
    }
    Ok(groups.map(|mut group| {
        group.sort_unstable();
        group.into_iter().map(|(_, _, _, w)| w).collect()
    }))
}

// Correspondences from good-dict-rs, including voiced pairs and cluster reductions.
fn get_similar_codas(coda: &str) -> Vec<String> {
    let mut res = Vec::new();
    let substitutions = [
        ("t", "d"),
        ("d", "t"),
        ("s", "z"),
        ("z", "s"),
        ("p", "b"),
        ("b", "p"),
        ("k", "ɡ"),
        ("ɡ", "k"),
        ("f", "v"),
        ("v", "f"),
        ("ʃ", "ʧ"),
        ("ʧ", "ʃ"),
        ("ʃ", "s"),
        ("s", "ʃ"),
        ("ʃ", "st"),
        ("ʃ", "sp"),
        ("nʧən", "nʃən"),
        ("nʃən", "nʧən"),
        ("ʧən", "ʃən"),
        ("ʃən", "ʧən"),
        ("m", "n"),
        ("n", "m"),
        ("n", "ŋ"),
        ("ŋ", "n"),
        ("m", "nd"),
        ("m", "nt"),
        ("rt", "rd"),
        ("rd", "rt"),
        ("rt", "rn"),
        ("rd", "rn"),
        ("st", "s"),
        ("s", "st"),
        ("nd", "nt"),
        ("nt", "nd"),
        ("nd", "n"),
        ("nt", "n"),
        ("ld", "lt"),
        ("lt", "ld"),
        ("ld", "l"),
        ("mp", "m"),
        ("mb", "m"),
        ("ʤɪk", "tɪk"),
        ("ʤɪk", "sɪk"),
        ("ʤɪk", "k"),
    ];
    for (src, dst) in substitutions {
        if let Some(prefix) = coda.strip_suffix(src) {
            res.push(format!("{prefix}{dst}"));
        }
        if coda.contains(src) {
            res.push(coda.replace(src, dst));
        }
    }
    if (coda.ends_with('s') || coda.ends_with('z') || coda.ends_with('d') || coda.ends_with('t'))
        && coda.len() > 1
    {
        res.push(coda[..coda.len() - 1].to_string());
    }
    res.retain(|c| c != coda && !c.is_empty());
    res.sort();
    res.dedup();
    res
}
