use super::*;
use cozy_chess::{Board, Color, Square, util::parse_san_move};
use std::collections::HashMap;

pub(super) fn read(bytes: &[u8], ext: &str, cancel: &AtomicBool) -> Result<Report, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Expected UTF-8 text")?
        .trim_start_matches('\u{feff}');
    if ext == "pgn" {
        pgn(text, cancel)
    } else {
        genealogy(text, cancel)
    }
}

/// Top-level GEDCOM records. Nested source citations do not create records.
#[derive(Default)]
pub struct FamilyInventory {
    pub people: usize,
    pub families: usize,
    pub sources: usize,
}

/// Count independent records without materializing links or personal data.
pub fn family_inventory(bytes: &[u8], token: &AtomicBool) -> Result<FamilyInventory, String> {
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Expected UTF-8 GEDCOM")?
        .trim_start_matches('\u{feff}');
    let mut stats = FamilyInventory::default();
    for (level, tag, value) in genealogy_lines(text)? {
        if token.load(Ordering::Relaxed) {
            return Err("Genealogy cancelled".into());
        }
        if level == "0" && tag.starts_with('@') {
            match value {
                "INDI" => stats.people += 1,
                "FAM" => stats.families += 1,
                "SOUR" => stats.sources += 1,
                _ => {}
            }
        }
    }
    Ok(stats)
}

fn genealogy_lines(text: &str) -> Result<impl Iterator<Item = (&str, &str, &str)>, String> {
    if !text.starts_with("0 HEAD") {
        return Err("Missing GEDCOM header".into());
    }
    Ok(text.lines().filter_map(|line| {
        let mut fields = line.splitn(3, ' ');
        Some((
            fields.next()?,
            fields.next()?,
            fields.next().unwrap_or_default(),
        ))
    }))
}

fn genealogy(text: &str, token: &AtomicBool) -> Result<Report, String> {
    let mut report = Report::new("GEDCOM");
    let mut ids = HashMap::new();
    let mut relationships = Vec::new();
    let mut person = None;
    let mut people = 0;
    let mut context = "";
    for (level, tag, value) in genealogy_lines(text)? {
        if token.load(Ordering::Relaxed) {
            return Err("Genealogy cancelled".into());
        }
        if level == "0" {
            person = None;
            context = "";
            if !matches!(value, "INDI" | "FAM") || !tag.starts_with('@') {
                continue;
            }
            if !report.row(tag, if value == "INDI" { "Person" } else { "Family" }, tag) {
                break;
            }
            people += usize::from(value == "INDI");
            let i = report.rows.len() - 1;
            if ids.insert(tag, i).is_some() {
                return Err("Duplicate GEDCOM reference".into());
            }
            person = Some(i);
            continue;
        }
        let Some(i) = person else { continue };
        update_record(
            &mut report.rows[i],
            &mut context,
            level,
            tag,
            value,
            &mut report.limited,
        );
        if matches!(tag, "CHIL" | "HUSB" | "WIFE" | "FAMC" | "FAMS") {
            if relationships.len() >= 50_000 {
                report.limited = true;
                break;
            }
            relationships.push((i, value));
        }
    }
    if people == 0 {
        return Err("No individuals found".into());
    }
    report.summary = format!(
        "{people} people · {} families · select a relative or family link",
        report.rows.len() - people
    );
    report.visual = Visual::Family(family_links(&ids, relationships));
    report.text_bytes = report
        .rows
        .iter()
        .map(|r| r.name.capacity() + r.value.capacity() + r.detail.capacity())
        .sum();
    Ok(report)
}

fn family_links(ids: &HashMap<&str, usize>, relationships: Vec<(usize, &str)>) -> Vec<Vec<usize>> {
    let mut links = vec![vec![]; ids.len()];
    for (i, to) in relationships {
        if let Some(&j) = ids.get(to) {
            links[i].push(j);
            links[j].push(i);
        }
    }
    for row in &mut links {
        row.sort_unstable();
        row.dedup();
    }
    links
}

fn update_record<'a>(
    row: &mut Row,
    context: &mut &'a str,
    level: &str,
    tag: &'a str,
    value: &str,
    limited: &mut bool,
) {
    if level == "1" {
        *context = tag;
    }
    if tag == "NAME" && level == "1" {
        row.name = value[..value.floor_char_boundary(512)].replace('/', "");
        *limited |= value.len() > 512;
    } else if tag == "DATE" && matches!(*context, "BIRT" | "DEAT" | "MARR") {
        if row.value.len() + value.len() <= 1024 {
            row.value += &format!(" · {context} {value}");
        } else {
            *limited = true;
        }
    }
    if row.detail.len() + tag.len() + value.len() <= 256 << 10 {
        row.detail += &format!("\n{tag}  {value}");
    } else {
        *limited = true;
    }
}

fn position(board: &Board) -> [u8; 64] {
    std::array::from_fn(|i| {
        let square = Square::index(i ^ 56);
        let Some(piece) = board.piece_on(square) else {
            return b' ';
        };
        let letter = b"pnbrqk"[piece as usize];
        if board.color_on(square) == Some(Color::White) {
            letter.to_ascii_uppercase()
        } else {
            letter
        }
    })
}
fn mainline(text: &str) -> Result<String, String> {
    let mut out = String::new();
    let mut nesting = 0u32;
    let mut comment = false;
    for line in text.lines() {
        if line.starts_with('%') {
            continue;
        }
        for c in line.chars() {
            match c {
                '}' if comment => {
                    comment = false;
                    out.push(' ');
                }
                _ if comment => (),
                '{' => comment = true,
                ';' => break,
                '(' => {
                    if nesting == 0 {
                        out.push(' ');
                    }
                    nesting += 1;
                }
                ')' => {
                    nesting = nesting
                        .checked_sub(1)
                        .ok_or("Unexpected PGN variation end")?
                }
                _ if nesting == 0 => out.push(c),
                _ => (),
            }
        }
        out.push(' ');
    }
    if comment || nesting != 0 {
        return Err("Unclosed PGN variation or comment".into());
    }
    Ok(out)
}
struct Game<'a> {
    tags: HashMap<&'a str, &'a str>,
    moves: String,
    multiple: bool,
}
fn first_game(text: &str) -> Result<Game<'_>, String> {
    let mut tags = HashMap::new();
    let mut moves = String::new();
    let mut multiple = false;
    for line in text.lines().map(str::trim).filter(|s| !s.is_empty()) {
        if line.starts_with('[') {
            if !moves.is_empty() {
                multiple = true;
                break;
            }
            let (key, value) = line
                .trim_matches(['[', ']'])
                .split_once(char::is_whitespace)
                .ok_or("Malformed PGN tag")?;
            if key.len() > 128 || value.len() > 4096 || tags.len() >= 256 {
                return Err("Oversized PGN header".into());
            }
            tags.insert(key, value.trim().trim_matches('"'));
        } else {
            moves.push_str(line);
            moves.push('\n');
        }
    }
    Ok(Game {
        tags,
        moves,
        multiple,
    })
}

/// A multi-game PGN uses the same first main line as the board viewer.
/// Invalid or over-budget play does not discard the explicit game headers.
pub struct ChessInventory<'a> {
    pub tags: HashMap<&'a str, &'a str>,
    pub plies: Option<usize>,
    pub result: Option<String>,
}

pub fn chess_inventory<'a>(
    bytes: &'a [u8],
    cancel: &AtomicBool,
) -> Result<ChessInventory<'a>, String> {
    if bytes.len() > 4 << 20 || cancel.load(Ordering::Relaxed) {
        return Err("Oversized or cancelled chess record".into());
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|_| "Expected UTF-8 PGN")?
        .trim_start_matches('\u{feff}');
    let game = first_game(text)?;
    let mut result = game.tags.get("Result").map(|v| v.to_string());
    let mut plies = 0;
    let valid = game.start().and_then(|start| {
        walk(&game, start, cancel, |_, _, _, _| {
            plies += 1;
            plies <= MAX_ROWS
        })
    });
    if cancel.load(Ordering::Relaxed) {
        return Err("PGN cancelled".into());
    }
    if let Ok(Some(end)) = &valid
        && result.is_none()
    {
        result = Some(end.to_string());
    }
    Ok(ChessInventory {
        tags: game.tags,
        result,
        plies: (valid.is_ok() && plies <= MAX_ROWS).then_some(plies),
    })
}

impl Game<'_> {
    fn start(&self) -> Result<Board, String> {
        match self.tags.get("FEN") {
            Some(f) => Board::from_fen(f, false).map_err(|_| "Invalid starting FEN".into()),
            None => Ok(Board::default()),
        }
    }
}

// Validate the legal main line once per reader. Inventory needs no boards
// or move labels and counts each successful half-move just once.
fn walk(
    game: &Game<'_>,
    mut board: Board,
    token: &AtomicBool,
    mut visit: impl FnMut(&Board, &str, cozy_chess::Move, u16) -> bool,
) -> Result<Option<&'static str>, String> {
    for raw in mainline(&game.moves)?.split_whitespace() {
        if token.load(Ordering::Relaxed) {
            return Err("PGN cancelled".into());
        }
        let word = raw.split('$').next().unwrap_or_default();
        let mv = word
            .rsplit('.')
            .next()
            .unwrap_or_default()
            .trim_end_matches(['!', '?']);
        if mv.is_empty() {
            continue;
        }
        if let Some(end) = ["1-0", "0-1", "1/2-1/2", "*"]
            .into_iter()
            .find(|e| *e == mv)
        {
            return Ok(Some(end));
        }
        if !mv.is_ascii() || mv.len() > 16 {
            return Err("Invalid algebraic move".into());
        }
        let action = parse_san_move(&board, mv).map_err(|_| format!("Illegal PGN move {mv}"))?;
        let number = board.fullmove_number();
        board.try_play(action).map_err(|_| "Illegal PGN position")?;
        if !visit(&board, mv, action, number) {
            break;
        }
    }
    Ok(None)
}

fn pgn(text: &str, token: &AtomicBool) -> Result<Report, String> {
    let game = first_game(text)?;
    let tags = &game.tags;
    let board = game.start()?;
    let tag = |name, default| tags.get(name).copied().unwrap_or(default);
    let mut report = Report::new(format!(
        "{}  ·  {}",
        tag("White", "White"),
        tag("Black", "Black")
    ));
    report.limited = game.multiple;
    report.summary = format!(
        "{}   {}   {}   ·   Main line",
        tag("Event", ""),
        tag("Date", ""),
        tag("Result", "")
    );
    report.row("Starting position", "", board.to_string());
    let mut boards = vec![position(&board)];
    walk(&game, board, token, |board, mv, action, number| {
        let turn = if board.side_to_move() == Color::Black {
            "."
        } else {
            "..."
        };
        if !report.row(
            format!("{number}{turn} {mv}"),
            action.to_string(),
            board.to_string(),
        ) {
            return false;
        }
        boards.push(position(board));
        true
    })?;
    if boards.len() < 2 && tags.is_empty() {
        return Err("No PGN moves found".into());
    }
    report.visual = Visual::Board(boards);
    Ok(report)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pgn_tracks_positions_and_skips_variations() {
        let r = pgn(
            "[Event \"Sample\"]\n1.e4 {test} (1. d4) e5 2. Nf3 *",
            &AtomicBool::new(false),
        )
        .unwrap();
        let Visual::Board(b) = r.visual else { panic!() };
        assert_eq!(b.len(), 4);
        assert_eq!(b[1][36], b'P');
        assert_eq!(b[3][45], b'N');
        assert!(pgn("1. Qe8", &AtomicBool::new(false)).is_err());
    }
    #[test]
    fn inventory_skips_nested_references_and_header_sources() {
        let records =
            b"0 HEAD\n1 SOUR Example\n0 @I1@ INDI\n1 SOUR @S1@\n0 @F1@ FAM\n0 @S1@ SOUR\n0 TRLR";
        let stats = family_inventory(records, &false.into()).unwrap();
        assert_eq!((stats.people, stats.families, stats.sources), (1, 1, 1));
    }

    #[test]
    fn family_links_are_bidirectional() {
        let doc = genealogy(
            "0 HEAD\n0 @I1@ INDI\n1 NAME Test /Example/\n0 @F1@ FAM\n1 CHIL @I1@\n0 TRLR",
            &AtomicBool::new(false),
        )
        .unwrap();
        let Visual::Family(links) = doc.visual else {
            panic!()
        };
        assert_eq!(links, [vec![1], vec![0]]);
    }
}
