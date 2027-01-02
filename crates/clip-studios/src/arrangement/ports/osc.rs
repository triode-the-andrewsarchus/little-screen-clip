//! OSC on IPv4 loopback. A datagram contains one immediate message:
//! `/midi ,m` for channel messages, or `/sysex ,b` for a complete SysEx.
use super::{InputSink, MAX_MESSAGE};
use std::{
    io::{self, ErrorKind},
    net::{Ipv4Addr, UdpSocket},
    time::Instant,
};

const MIDI: &[u8] = b"/midi\0\0\0,m\0\0";
const SYSEX: &[u8] = b"/sysex\0\0,b\0\0";
const MAX_PACKET: usize = SYSEX.len() + 4 + MAX_MESSAGE;

pub(super) fn bind(port: u16) -> io::Result<UdpSocket> {
    let socket = UdpSocket::bind((Ipv4Addr::LOCALHOST, port))?;
    socket.set_nonblocking(true)?;
    Ok(socket)
}

pub(super) fn connect(port: u16) -> io::Result<UdpSocket> {
    let socket = bind(0)?;
    socket.connect((Ipv4Addr::LOCALHOST, port))?;
    Ok(socket)
}

pub(super) fn receive(socket: &UdpSocket, sink: &InputSink, budget: usize) -> io::Result<()> {
    let mut packet = [0; MAX_PACKET + 1];
    for _ in 0..budget {
        match socket.recv_from(&mut packet) {
            Ok((len, peer)) if peer.ip().is_loopback() => {
                if len > MAX_PACKET {
                    sink.dropped();
                } else if let Some(bytes) = decode(&packet[..len]) {
                    sink.receive(Instant::now(), bytes);
                }
            }
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::WouldBlock => return Ok(()),
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            Err(error) => return Err(error),
        }
    }
    Ok(())
}

pub(super) fn send(socket: &UdpSocket, bytes: &[u8]) -> io::Result<()> {
    if bytes[0] == 0xf0 {
        socket.send(&encode_sysex(bytes))?;
    } else {
        socket.send(&encode_midi(bytes))?;
    }
    Ok(())
}

pub(super) fn encode_midi(bytes: &[u8]) -> [u8; MIDI.len() + 4] {
    let mut packet = [0; MIDI.len() + 4];
    packet[..MIDI.len()].copy_from_slice(MIDI);
    // The OSC MIDI argument puts a port byte before the status and data.
    packet[MIDI.len() + 1..][..bytes.len()].copy_from_slice(bytes);
    packet
}

pub(super) fn encode_sysex(bytes: &[u8]) -> Vec<u8> {
    let len = SYSEX.len() + 4 + bytes.len().next_multiple_of(4);
    let mut packet = Vec::with_capacity(len);
    packet.extend_from_slice(SYSEX);
    packet.extend_from_slice(&(bytes.len() as u32).to_be_bytes());
    packet.extend_from_slice(bytes);
    packet.resize(len, 0);
    packet
}

pub(super) fn decode(packet: &[u8]) -> Option<&[u8]> {
    if let Some(midi) = packet.strip_prefix(MIDI) {
        return match midi {
            [_, 0xc0..=0xdf, _, _] => Some(&midi[1..3]),
            [_, 0x80..=0xbf | 0xe0..=0xef, _, _] => Some(&midi[1..]),
            _ => None,
        };
    }
    let blob = packet.strip_prefix(SYSEX)?;
    let (len, padded) = blob.split_first_chunk::<4>()?;
    let len = u32::from_be_bytes(*len) as usize;
    if len > MAX_MESSAGE || padded.len() != len.next_multiple_of(4) {
        return None;
    }
    let (bytes, padding) = padded.split_at(len);
    (bytes.first() == Some(&0xf0) && padding.iter().all(|&b| b == 0)).then_some(bytes)
}
