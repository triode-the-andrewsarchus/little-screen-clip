//! Decode the bounded Aseprite snapshot without loading the desktop executable.
#![forbid(unsafe_code)]

fn main() -> Result<(), String> {
    clip_file_formats::reference::sprite::worker()
}
