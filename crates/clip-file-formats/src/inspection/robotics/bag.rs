//! ROS bag v2 chunks. Prefer the connection table at the index position
//! when present. Unindexed recordings can carry inline connections instead.
use super::{Collector, wire::Wire};
use std::{
    borrow::Cow,
    collections::HashMap,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
};

const MAGIC: &[u8] = b"#ROSBAG V2.0\n";
const MAX_CHUNK: usize = 64 << 20;
type Connections = HashMap<u32, usize>;

struct Header<'a>(&'a [u8]);
impl<'a> Header<'a> {
    fn field(&self, key: &str) -> Result<&'a [u8], String> {
        let mut input = Wire::plain(self.0);
        for _ in 0..64 {
            let Some(entry) = input.sequence() else { break };
            if let Some(v) = entry
                .strip_prefix(key.as_bytes())
                .and_then(|b| b.strip_prefix(b"="))
            {
                return Ok(v);
            }
        }
        Err(format!("Missing bag field {key}"))
    }
    fn text(&self, key: &str) -> Result<&'a str, String> {
        std::str::from_utf8(self.field(key)?).map_err(|e| e.to_string())
    }
    fn op(&self) -> Result<u8, String> {
        self.field("op")?
            .first()
            .copied()
            .ok_or_else(|| "Missing bag opcode".into())
    }
    fn number(&self, key: &str) -> Result<u32, String> {
        Wire::plain(self.field(key)?)
            .u32()
            .ok_or_else(|| "Missing bag integer".into())
    }
}

fn segment(input: &mut impl Read, max: usize) -> Result<Vec<u8>, String> {
    let mut size = [0; 4];
    input.read_exact(&mut size).map_err(|e| e.to_string())?;
    let size = u32::from_le_bytes(size) as usize;
    if size > max {
        return Err("Bag segment exceeds preview limit".into());
    }
    let mut data = vec![0; size];
    input.read_exact(&mut data).map_err(|e| e.to_string())?;
    Ok(data)
}

pub(super) fn read(file: &mut File, c: &mut Collector<'_>) -> Result<(), String> {
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    let mut input = BufReader::new(file);
    let (end, count, _) = bag_header(&mut input)?;
    let start = input.stream_position().map_err(|e| e.to_string())?;
    let mut channels = Connections::new();
    let end = if end == 0 {
        len
    } else {
        if !(start..=len).contains(&end) {
            return Err("Bag index outside source".into());
        }
        read_index(&mut input, end, count, &mut channels, c)?;
        input
            .seek(SeekFrom::Start(start))
            .map_err(|e| e.to_string())?;
        end
    };
    read_records(input, end, &mut channels, c)
}

fn bag_header(mut input: impl Read) -> Result<(u64, u32, Option<u32>), String> {
    let mut magic = [0; 13];
    input.read_exact(&mut magic).map_err(|e| e.to_string())?;
    if magic != MAGIC {
        return Err("Expected a ROS bag v2 recording".into());
    }
    let header = segment(&mut input, 1 << 16)?;
    let h = Header(&header);
    if h.op()? != 3 {
        return Err("Missing bag file header".into());
    }
    let end = Wire::plain(h.field("index_pos")?)
        .u64()
        .ok_or("Invalid bag index")?;
    segment(&mut input, 1 << 16)?;
    Ok((end, h.number("conn_count")?, h.number("chunk_count").ok()))
}
fn read_index(
    mut input: impl Read + Seek,
    end: u64,
    count: u32,
    channels: &mut Connections,
    c: &mut Collector<'_>,
) -> Result<(), String> {
    input
        .seek(SeekFrom::Start(end))
        .map_err(|e| e.to_string())?;
    for _ in 0..count.min(1024) {
        let header = segment(&mut input, 1 << 16)?;
        let info = segment(&mut input, 1 << 20)?;
        if !c.admit(header.len() + info.len())? {
            return Ok(());
        }
        connection(&Header(&header), &info, channels, c)?;
    }
    Ok(())
}
fn read_records(
    mut input: impl Read + Seek,
    end: u64,
    channels: &mut Connections,
    c: &mut Collector<'_>,
) -> Result<(), String> {
    while !c.partial && input.stream_position().map_err(|e| e.to_string())? < end {
        let head = segment(&mut input, 1 << 16)?;
        let data = segment(&mut input, MAX_CHUNK)?;
        if !c.admit(head.len() + data.len())? {
            break;
        }
        let h = Header(&head);
        if h.op()? == 5 {
            let bytes = unpack(&h, &data)?;
            chunk(&bytes, channels, c)?;
        } else {
            item(&h, &data, channels, c)?;
        }
    }
    Ok(())
}

fn unpack<'a>(h: &Header<'_>, data: &'a [u8]) -> Result<Cow<'a, [u8]>, String> {
    let size = h.number("size")? as usize;
    if size > MAX_CHUNK {
        return Err("ROS chunk exceeds preview limit".into());
    }
    let mut reader: Box<dyn Read + '_> = match h.field("compression")? {
        b"none" if size == data.len() => return Ok(Cow::Borrowed(data)),
        b"bz2" => Box::new(bzip2::read::BzDecoder::new(data)),
        b"lz4" => Box::new(lz4_flex::frame::FrameDecoder::new(data)),
        _ => return Err("Unsupported ROS chunk or incorrect length".into()),
    };
    let mut result = vec![0; size];
    reader.read_exact(&mut result).map_err(|e| e.to_string())?;
    if reader.read(&mut [0]).map_err(|e| e.to_string())? != 0 {
        return Err("Oversized ROS chunk".into());
    }
    Ok(Cow::Owned(result))
}

fn chunk(bytes: &[u8], channels: &mut Connections, c: &mut Collector<'_>) -> Result<(), String> {
    let mut r = Wire::plain(bytes);
    while !r.rest().is_empty() {
        let h = r.sequence().ok_or("Truncated ROS record")?;
        let data = r.sequence().ok_or("Truncated ROS payload")?;
        if !c.admit(h.len() + data.len() + 8)? {
            break;
        }
        item(&Header(h), data, channels, c)?;
    }
    Ok(())
}

fn item(
    h: &Header<'_>,
    data: &[u8],
    channels: &mut Connections,
    c: &mut Collector<'_>,
) -> Result<(), String> {
    match h.op()? {
        7 => connection(h, data, channels, c),
        2 => {
            let id = channels
                .get(&h.number("conn")?)
                .ok_or("Missing bag connection")?;
            let t = Wire::plain(h.field("time")?)
                .timestamp()
                .ok_or("Invalid ROS timestamp")?;
            c.message(*id, t, None, data)
        }
        _ => Ok(()),
    }
}

fn connection(
    h: &Header<'_>,
    info: &[u8],
    channels: &mut Connections,
    c: &mut Collector<'_>,
) -> Result<(), String> {
    if h.op()? != 7 || channels.len() > 4096 {
        return Err("Invalid ROS connection table".into());
    }
    let id = h.number("conn")?;
    let topic = c.topic(h.text("topic")?, Header(info).text("type")?, "ros1")?;
    channels.insert(id, topic);
    Ok(())
}

// v2 stores connection headers and per-chunk time ranges/counts at the
// end of the file. Seek straight there even for compressed recordings.
pub(super) fn inventory(
    file: &mut File,
    size: u64,
    token: &super::AtomicBool,
) -> Result<Option<super::Inventory>, String> {
    let mut input = BufReader::new(file);
    let (index, connections, Some(chunks)) = bag_header(&mut input)? else {
        return Ok(None);
    };
    if index == 0
        || connections > 1024
        || chunks == 0
        || chunks > 16384
        || size.checked_sub(index).is_none_or(|n| n > 4 << 20)
    {
        return Ok(None);
    }
    let mut c = Collector::counts(token);
    let mut channels = Connections::new();
    read_index(&mut input, index, connections, &mut channels, &mut c)?;
    let (mut start, mut end, mut messages) = (u64::MAX, 0, 0u64);
    for _ in 0..chunks {
        if !c.admit(1)? {
            return Ok(None);
        }
        let ([first, last], count) = chunk_info(&mut input, &channels)?;
        start = start.min(first);
        end = end.max(last);
        messages += count;
    }
    let topics = c.finish()?.topics.len();
    Ok(Some(super::Inventory::from_times(
        topics,
        messages,
        [start, end],
    )))
}

// CHUNK_INFO pairs are (connection ID, message count). Each header and
// table must describe the same number of complete entries.
fn chunk_info(input: &mut impl Read, channels: &Connections) -> Result<([u64; 2], u64), String> {
    let head = segment(input, 65536)?;
    let h = Header(&head);
    let data = segment(input, 65536)?;
    let (rows, tail) = data.as_chunks::<8>();
    if h.op()? != 6 || !tail.is_empty() || rows.len() != h.number("count")? as usize {
        return Err("Invalid ROS chunk index".into());
    }
    let stamp = |name| {
        Wire::plain(h.field(name)?)
            .timestamp()
            .ok_or_else(|| "Invalid ROS chunk time".to_string())
    };
    let range = [stamp("start_time")?, stamp("end_time")?];
    let mut messages = 0u64;
    for row in rows {
        let (id, count) = row.split_first_chunk::<4>().unwrap();
        if !channels.contains_key(&u32::from_le_bytes(*id)) {
            return Err("Missing ROS connection ID".into());
        }
        messages += u64::from(u32::from_le_bytes(count.try_into().unwrap()));
    }
    Ok((range, messages))
}
