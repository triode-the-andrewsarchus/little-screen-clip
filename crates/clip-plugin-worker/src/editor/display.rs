//! X11 exists only on the private display provisioned for this worker.
use anyhow::{Context, Result, bail, ensure};
use manguebyte_host::editor::EditorSize;
use std::num::NonZeroU32;
use x11rb::{
    COPY_DEPTH_FROM_PARENT, CURRENT_TIME,
    connection::Connection,
    protocol::{xproto::*, xtest::ConnectionExt as _},
    rust_connection::RustConnection,
};

pub const MAX_WIDTH: u32 = 3072;
pub const MAX_HEIGHT: u32 = 2048;

pub struct Display {
    conn: RustConnection,
    root: Window,
    pub window: NonZeroU32,
    pub size: EditorSize,
    keys: GetKeyboardMappingReply,
}

impl Display {
    pub fn new() -> Result<Self> {
        let (conn, index) = x11rb::connect(Some(":91"))?;
        let setup = conn.setup();
        let screen = &setup.roots[index];
        validate_screen(screen, setup)?;
        let root = screen.root;
        let window = NonZeroU32::new(conn.generate_id()?).context("Invalid X11 window")?;
        let keys = conn
            .get_keyboard_mapping(setup.min_keycode, setup.max_keycode - setup.min_keycode + 1)?
            .reply()?;
        conn.create_window(
            COPY_DEPTH_FROM_PARENT,
            window.get(),
            root,
            0,
            0,
            640,
            480,
            0,
            WindowClass::INPUT_OUTPUT,
            0,
            &CreateWindowAux::new()
                .override_redirect(1)
                .background_pixel(screen.black_pixel),
        )?
        .check()?;
        conn.map_window(window.get())?.check()?;
        conn.set_input_focus(InputFocus::PARENT, window.get(), CURRENT_TIME)?
            .check()?;
        conn.xtest_get_version(2, 2)?.reply()?;
        Ok(Self {
            conn,
            window,
            root,
            keys,
            size: EditorSize::new(640, 480),
        })
    }

    pub fn resize(&mut self, size: EditorSize) -> Result<()> {
        ensure!(
            (1..=MAX_WIDTH).contains(&size.width) && (1..=MAX_HEIGHT).contains(&size.height),
            "Unsupported native editor dimensions"
        );
        if self.size != size {
            self.conn
                .configure_window(
                    self.window.get(),
                    &ConfigureWindowAux::new()
                        .width(size.width)
                        .height(size.height),
                )?
                .check()?;
            self.size = size;
        }
        Ok(())
    }

    pub fn events(&self, events: &[[u32; 3]]) -> Result<()> {
        for &[kind, a, b] in events {
            let (event, detail, x, y) = match kind {
                0 => (
                    MOTION_NOTIFY_EVENT,
                    0,
                    a.min(self.size.width - 1) as i16,
                    b.min(self.size.height - 1) as i16,
                ),
                1 | 2 if (1..=32).contains(&a) => (
                    if kind == 1 {
                        BUTTON_PRESS_EVENT
                    } else {
                        BUTTON_RELEASE_EVENT
                    },
                    a as u8,
                    0,
                    0,
                ),
                3 | 4 if a != 0 => {
                    let Some(key) = self.keycode(a) else { continue };
                    (
                        if kind == 3 {
                            KEY_PRESS_EVENT
                        } else {
                            KEY_RELEASE_EVENT
                        },
                        key,
                        0,
                        0,
                    )
                }
                _ => bail!("Invalid editor event"),
            };
            self.conn
                .xtest_fake_input(event, detail, CURRENT_TIME, self.root, x, y, 0)?;
        }
        self.conn.flush()?;
        Ok(())
    }

    fn keycode(&self, keysym: u32) -> Option<u8> {
        let width = self.keys.keysyms_per_keycode as usize;
        let i = self
            .keys
            .keysyms
            .chunks(width)
            .position(|row| row.contains(&keysym))?;
        self.conn.setup().min_keycode.checked_add(i as u8)
    }

    pub fn pixels(&self) -> Result<Vec<u8>> {
        let EditorSize { width, height } = self.size;
        let reply = self
            .conn
            .get_image(
                ImageFormat::Z_PIXMAP,
                self.root,
                0,
                0,
                width as u16,
                height as u16,
                u32::MAX,
            )?
            .reply()?;
        ensure!(
            reply.depth == 24 && reply.data.len() == (width * height * 4) as usize,
            "Bad editor capture"
        );
        Ok(reply.data)
    }
}

fn validate_screen(screen: &Screen, setup: &Setup) -> Result<()> {
    ensure!(
        screen.width_in_pixels as u32 == MAX_WIDTH
            && screen.height_in_pixels as u32 == MAX_HEIGHT
            && screen.root_depth == 24,
        "Unexpected private screen"
    );
    ensure!(
        setup.image_byte_order == ImageOrder::LSB_FIRST
            && setup
                .pixmap_formats
                .iter()
                .any(|f| f.depth == 24 && f.bits_per_pixel == 32),
        "Expected BGRX pixels"
    );
    Ok(())
}
