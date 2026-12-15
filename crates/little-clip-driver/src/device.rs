//! Trofeo Vision USB hardware interface and protocol communication.

use rusb::{DeviceHandle, GlobalContext};
use std::time::{Duration, Instant};
use thiserror::Error;
use tracing::{debug, info, warn};

/// Winbond Vendor ID (0x0416).
pub const VID_WINBOND: u16 = 0x0416;
/// Trofeo Vision Product ID (0x5408).
pub const PID_TROFEO: u16 = 0x5408;

/// USB OUT bulk endpoint for sending handshake and frame data.
pub const EP_OUT: u8 = 0x09;
/// USB IN bulk endpoint for receiving handshake responses and ACKs.
pub const EP_IN: u8 = 0x81;
/// Default USB interface index.
pub const USB_INTERFACE: u8 = 0;

/// Fixed chunk packet size in bytes.
pub const CHUNK_SIZE: usize = 512;
/// Size of chunk header preceding image bytes.
pub const CHUNK_HEADER_SIZE: usize = 16;
/// Usable image payload capacity per chunk packet.
pub const CHUNK_DATA_SIZE: usize = 496;
/// Bulk burst write transfer size.
pub const USB_BURST_WRITE_SIZE: usize = 4096;
/// Maximum allowed single frame JPEG payload size in bytes.
pub const MAX_JPEG_PAYLOAD_BYTES: usize = 450_000;

/// Trofeo Vision protocol requires chunk count to be padded to multiples of 4 (2048-byte burst alignment).
pub const CHUNK_BURST_ALIGNMENT: usize = 4;
/// Fixed size of the USB ACK response packet in bytes.
pub const USB_ACK_SIZE: usize = 512;

fn frame_chunk_layout(total_size: usize) -> (usize, usize) {
    if total_size == 0 {
        return (1, 0);
    }

    let num_chunks = total_size.div_ceil(CHUNK_DATA_SIZE);
    let last_chunk_data = total_size - ((num_chunks - 1) * CHUNK_DATA_SIZE);
    (num_chunks, last_chunk_data)
}

/// USB timeout for handshake requests.
pub const TIMEOUT_HANDSHAKE: Duration = Duration::from_millis(1500);
/// USB timeout for bulk frame writes.
pub const TIMEOUT_WRITE: Duration = Duration::from_millis(5000);
/// USB timeout for bulk ACK responses.
pub const TIMEOUT_READ: Duration = Duration::from_millis(1500);

/// Errors encountered when communicating with Trofeo Vision USB hardware.
#[derive(Debug, Error)]
pub enum DriverError {
    /// Trofeo Vision display device was not found on the USB bus.
    #[error("Device not found (0416:5408)")]
    DeviceNotFound,
    /// Underlying USB transport error from `rusb`.
    #[error("USB error: {0}")]
    Usb(#[from] rusb::Error),
    /// Device failed initial handshake or returned invalid response signature.
    #[error("Handshake failed: {0}")]
    HandshakeFailed(String),
    /// Rendered frame payload exceeded maximum allowable size limit.
    #[error("Payload too large: {size} bytes (limit {MAX_JPEG_PAYLOAD_BYTES} bytes)")]
    PayloadTooLarge { size: usize },
    /// Bulk write transfer or ACK read failed.
    #[error("Frame write failed: {0}")]
    WriteFailed(String),
}

/// Hardware identification and handshake parameters reported by the display.
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    /// USB Vendor ID.
    pub vid: u16,
    /// USB Product ID.
    pub pid: u16,
    /// Hardware product model code returned by handshake.
    pub pm: u8,
    /// Hardware sub-model code returned by handshake.
    pub sub: u8,
    /// Chunk protocol command index negotiated during handshake.
    pub chunk_cmd: u8,
    /// Display resolution width in pixels.
    pub width: u32,
    /// Display resolution height in pixels.
    pub height: u32,
}

/// Active USB driver session connected to a Trofeo Vision secondary display.
pub struct TrofeoDriver {
    handle: DeviceHandle<GlobalContext>,
    /// Device parameters negotiated during handshake.
    pub info: DeviceInfo,
    serial: String,
    frame: Vec<u8>,
    last_probe: Instant,
}

impl TrofeoDriver {
    /// Discovers and opens the Trofeo Vision 9.16 device.
    pub fn open() -> Result<Self, DriverError> {
        info!(
            "Searching for Trofeo Vision USB device ({:04x}:{:04x})...",
            VID_WINBOND, PID_TROFEO
        );

        let handle = rusb::open_device_with_vid_pid(VID_WINBOND, PID_TROFEO)
            .ok_or(DriverError::DeviceNotFound)?;

        // Detach kernel driver if active
        if handle.kernel_driver_active(USB_INTERFACE).unwrap_or(false) {
            debug!("Detaching kernel driver on interface {}", USB_INTERFACE);
            if let Err(error) = handle.detach_kernel_driver(USB_INTERFACE) {
                warn!(%error, "Could not detach USB kernel driver before claiming interface");
            }
        }

        // Set configuration 1 and claim interface 0
        debug!("Setting active configuration...");
        if let Err(error) = handle.set_active_configuration(1) {
            debug!(%error, "Could not set USB configuration; trying existing configuration");
        }

        debug!("Claiming interface {}...", USB_INTERFACE);
        handle.claim_interface(USB_INTERFACE)?;

        // Read serial number now so we can detect stale handles later.
        let serial = handle
            .read_serial_number_string_ascii(&handle.device().device_descriptor()?)
            .unwrap_or_default();

        let mut driver = Self {
            handle,
            info: DeviceInfo {
                vid: VID_WINBOND,
                pid: PID_TROFEO,
                pm: 0,
                sub: 0,
                chunk_cmd: 1,
                width: 1920,
                height: 462,
            },
            serial,
            frame: Vec::new(),
            last_probe: Instant::now(),
        };

        driver.do_handshake()?;
        Ok(driver)
    }

    /// Performs the 2048-byte query -> 512-byte reply handshake.
    pub fn do_handshake(&mut self) -> Result<(), DriverError> {
        debug!("Performing handshake...");

        let mut query = vec![0u8; 2048];
        query[0] = 0x02;
        query[1] = 0xFF;
        query[8] = 0x01;

        // Write handshake packet to EP_OUT
        let written = self.handle.write_bulk(EP_OUT, &query, TIMEOUT_HANDSHAKE)?;
        if written != query.len() {
            return Err(DriverError::HandshakeFailed(format!(
                "short USB handshake write: expected {} bytes, wrote {written}",
                query.len()
            )));
        }
        debug!("Wrote {} handshake bytes", written);

        // Read 512-byte response from EP_IN
        let mut response = vec![0u8; 512];
        let read = self
            .handle
            .read_bulk(EP_IN, &mut response, TIMEOUT_HANDSHAKE)?;
        debug!("Read {} handshake response bytes", read);

        let (chunk_cmd, pm, sub) = parse_handshake_response(&response[..read])?;

        info!(
            "Trofeo handshake successful: variant={} (cmd={}), PM={}, SUB={}",
            if chunk_cmd == 2 { "LY1" } else { "LY" },
            chunk_cmd,
            pm,
            sub
        );

        self.info.pm = pm;
        self.info.sub = sub;
        self.info.chunk_cmd = chunk_cmd;
        Ok(())
    }

    /// Check that the underlying USB handle still points to the same
    /// live device by querying its descriptor and matching the serial number.
    /// Returns an error immediately if the device has reset and re-enumerated
    /// (stale fd case) or if it has fully disconnected.
    pub fn check_alive(&self) -> Result<(), DriverError> {
        let timeout = Duration::from_millis(500);
        let desc = self.handle.device().device_descriptor()?;
        let current_serial = self
            .handle
            .read_serial_number_string_ascii(&desc)
            .unwrap_or_default();
        if !self.serial.is_empty() && !current_serial.is_empty() && current_serial != self.serial {
            return Err(DriverError::Usb(rusb::Error::NoDevice));
        }
        // Also do a harmless control read (get device descriptor) to probe the bus.
        let mut buf = [0u8; 18];
        self.handle
            .read_control(
                rusb::request_type(
                    rusb::Direction::In,
                    rusb::RequestType::Standard,
                    rusb::Recipient::Device,
                ),
                0x06,   // GET_DESCRIPTOR
                0x0100, // Device descriptor
                0,
                &mut buf,
                timeout,
            )
            .map_err(DriverError::Usb)?;
        Ok(())
    }

    /// Prepares chunked USB frame from JPEG bytes and streams it to the display.
    pub fn send_frame(&mut self, jpeg_bytes: &[u8]) -> Result<(), DriverError> {
        let total_size = jpeg_bytes.len();
        let num_chunks = pack_frame(&mut self.frame, self.info.chunk_cmd, jpeg_bytes)?;
        // Every send still requires a complete ACK. Only the additional
        // identity check needs separate, slower control transfers.
        if self.last_probe.elapsed() >= Duration::from_secs(5) {
            self.check_alive()?;
            self.last_probe = Instant::now();
        }
        let buffer = &self.frame;
        // Send in bursts of 4096 bytes
        let total_bytes = buffer.len();
        let mut pos = 0;
        while pos < total_bytes {
            let remaining = total_bytes - pos;
            let write_size = if remaining >= USB_BURST_WRITE_SIZE {
                USB_BURST_WRITE_SIZE
            } else {
                remaining.min(2048)
            };

            let written =
                self.handle
                    .write_bulk(EP_OUT, &buffer[pos..pos + write_size], TIMEOUT_WRITE)?;
            if written != write_size {
                return Err(DriverError::WriteFailed(format!(
                    "short USB bulk write: expected {write_size} bytes, wrote {written}"
                )));
            }
            pos += write_size;
        }

        // Malformed or rejected acknowledgements use the same reconnect path
        // as transport errors.
        let mut ack = [0u8; USB_ACK_SIZE];
        let read = self
            .handle
            .read_bulk(EP_IN, &mut ack, TIMEOUT_READ)
            .map_err(|e| DriverError::WriteFailed(format!("ACK read failed: {e}")))?;
        validate_frame_ack(&ack[..read])?;

        debug!(
            "Frame sent successfully ({} bytes, {} chunks)",
            total_size, num_chunks
        );
        Ok(())
    }
}

fn pack_frame(
    buffer: &mut Vec<u8>,
    chunk_cmd: u8,
    jpeg_bytes: &[u8],
) -> Result<usize, DriverError> {
    let total_size = jpeg_bytes.len();
    if total_size > MAX_JPEG_PAYLOAD_BYTES {
        return Err(DriverError::PayloadTooLarge { size: total_size });
    }

    let (num_chunks, last_chunk_data) = frame_chunk_layout(total_size);

    let padded_chunks = num_chunks.next_multiple_of(CHUNK_BURST_ALIGNMENT);
    // Clear even previously used bytes so a short frame cannot leak an
    // earlier JPEG through reserved headers or the final burst padding.
    buffer.clear();
    buffer.resize(padded_chunks * CHUNK_SIZE, 0);

    for i in 0..num_chunks {
        let offset = i * CHUNK_SIZE;
        let is_last = i == num_chunks - 1;
        let data_len = if is_last {
            last_chunk_data
        } else {
            CHUNK_DATA_SIZE
        };

        // 16-byte chunk header
        buffer[offset] = 0x01;
        buffer[offset + 1] = 0xFF;
        buffer[offset + 2..offset + 6].copy_from_slice(&(total_size as u32).to_le_bytes());
        buffer[offset + 6..offset + 8].copy_from_slice(&(data_len as u16).to_le_bytes());
        buffer[offset + 8] = chunk_cmd;
        buffer[offset + 9..offset + 11].copy_from_slice(&(num_chunks as u16).to_le_bytes());
        buffer[offset + 11..offset + 13].copy_from_slice(&(i as u16).to_le_bytes());

        let src_offset = i * CHUNK_DATA_SIZE;
        buffer[offset + CHUNK_HEADER_SIZE..offset + CHUNK_HEADER_SIZE + data_len]
            .copy_from_slice(&jpeg_bytes[src_offset..src_offset + data_len]);
    }

    Ok(num_chunks)
}

fn validate_frame_ack(ack: &[u8]) -> Result<(), DriverError> {
    if ack.len() != USB_ACK_SIZE {
        return Err(DriverError::WriteFailed(format!(
            "Invalid frame ACK length: expected {USB_ACK_SIZE}, got {}",
            ack.len()
        )));
    }
    if ack[..2] != [0x03, 0xff] {
        return Err(DriverError::WriteFailed("Invalid frame ACK header".into()));
    }
    if ack[8] != 0x01 {
        return Err(DriverError::WriteFailed(format!(
            "Unexpected frame ACK status {:#04x}",
            ack[8]
        )));
    }
    Ok(())
}

impl Drop for TrofeoDriver {
    fn drop(&mut self) {
        let _ = self.handle.release_interface(USB_INTERFACE);
    }
}

fn parse_handshake_response(response: &[u8]) -> Result<(u8, u8, u8), DriverError> {
    if response.len() < 37 {
        return Err(DriverError::HandshakeFailed(format!(
            "Short handshake response ({} bytes)",
            response.len()
        )));
    }
    if response[0] != 3 || response[1] != 0xff || !matches!(response[8], 1 | 2) {
        return Err(DriverError::HandshakeFailed(format!(
            "Validation mismatch ([0]={:#x}, [1]={:#x}, [8]={:#x})",
            response[0], response[1], response[8],
        )));
    }

    let chunk_cmd = response[8];
    let (pm, sub) = if chunk_cmd == 2 {
        let pm = 49u8
            .checked_add(response[20])
            .ok_or_else(|| DriverError::HandshakeFailed("Handshake PM byte overflow".into()))?;
        let sub = response[22];
        (pm, sub)
    } else {
        let raw_pm = if response[20] <= 3 { 1 } else { response[20] };
        let pm = 64u8
            .checked_add(raw_pm)
            .ok_or_else(|| DriverError::HandshakeFailed("Handshake PM byte overflow".into()))?;
        let sub = response[22]
            .checked_add(1)
            .ok_or_else(|| DriverError::HandshakeFailed("Handshake SUB byte overflow".into()))?;
        (pm, sub)
    };

    Ok((chunk_cmd, pm, sub))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn handshake_version_offsets_accept_boundaries_and_reject_overflow() {
        let mut response = [0; 37];
        response[..2].copy_from_slice(&[3, 0xff]);
        for (variant, pm, sub, expected) in [
            (1, 0, 0, Some((1, 65, 1))),
            (1, 191, 254, Some((1, 255, 255))),
            (1, 192, 0, None),
            (1, 100, 255, None),
            (2, 206, 255, Some((2, 255, 255))),
            (2, 207, 0, None),
        ] {
            response[8] = variant;
            response[20] = pm;
            response[22] = sub;
            assert_eq!(parse_handshake_response(&response).ok(), expected);
        }
        assert!(parse_handshake_response(&response[..22]).is_err());
    }

    #[test]
    fn shorter_frame_reuses_storage_and_clears_every_padding_byte() {
        let mut frame = Vec::new();
        pack_frame(&mut frame, 1, &[0xab; CHUNK_DATA_SIZE * 5]).unwrap();
        let storage = frame.as_ptr();
        assert_eq!(pack_frame(&mut frame, 2, &[5, 6]).unwrap(), 1);
        assert_eq!(frame.as_ptr(), storage);
        assert_eq!(frame.len(), CHUNK_SIZE * CHUNK_BURST_ALIGNMENT);
        assert_eq!(frame[8], 2);
        assert_eq!(&frame[13..CHUNK_HEADER_SIZE], &[0; 3]);
        assert_eq!(&frame[CHUNK_HEADER_SIZE..][..2], &[5, 6]);
        assert!(frame[CHUNK_HEADER_SIZE + 2..].iter().all(|&byte| byte == 0));
        assert!(pack_frame(&mut frame, 1, &vec![0; MAX_JPEG_PAYLOAD_BYTES + 1]).is_err());
    }

    #[test]
    fn frame_ack_requires_complete_success_response() {
        let mut ack = [0; USB_ACK_SIZE];
        ack[..2].copy_from_slice(&[0x03, 0xff]);
        ack[8] = 1;
        assert!(validate_frame_ack(&ack).is_ok());
        assert!(validate_frame_ack(&ack[..USB_ACK_SIZE - 1]).is_err());
        assert!(validate_frame_ack(&[]).is_err());
        ack[8] = 0;
        assert!(validate_frame_ack(&ack).is_err());
        ack[8] = 1;
        ack[1] = 0;
        assert!(validate_frame_ack(&ack).is_err());
    }

    #[test]
    fn frame_chunk_layout_avoids_empty_final_chunk_for_exact_multiples() {
        assert_eq!(frame_chunk_layout(0), (1, 0));
        assert_eq!(frame_chunk_layout(1), (1, 1));
        assert_eq!(frame_chunk_layout(CHUNK_DATA_SIZE), (1, CHUNK_DATA_SIZE));
        assert_eq!(frame_chunk_layout(CHUNK_DATA_SIZE + 1), (2, 1));
    }
}
