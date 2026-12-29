//! Portable fallback font bytes shared by desktop and raster presentation.
//!
//! The original assets
//! and their license files remain in the canonical presentation asset directory.

/// Bundled Noto Sans CJK JP regular face (SIL OFL 1.1).
pub static CJK_FONT_BYTES: &[u8] =
    include_bytes!("../../little-clip-render/assets/fonts/NotoSansCJK-JP-Regular.ttf");
/// Bundled Noto Emoji regular monochrome face (SIL OFL 1.1).
pub static EMOJI_FONT_BYTES: &[u8] =
    include_bytes!("../../little-clip-render/assets/fonts/NotoEmoji-Regular.ttf");

/// Bundled metric-compatible Times, Helvetica and Courier families (SIL OFL 1.1).
pub static GRAPHVIZ_FONT_BYTES: &[&[u8]] = &[
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Arimo-Italic[wght].ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Arimo[wght].ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Cousine-Bold.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Cousine-BoldItalic.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Cousine-Italic.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Cousine-Regular.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Tinos-Bold.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Tinos-BoldItalic.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Tinos-Italic.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/graphviz/Tinos-Regular.ttf"),
];

/// SVG fallbacks for technical symbols, mathematical operators and arrows (SIL OFL 1.1).
pub static SYMBOL_FONT_BYTES: &[&[u8]] = &[
    include_bytes!("../../little-clip-render/assets/fonts/NotoSansSymbols-Regular.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/NotoSansSymbols2-Regular.ttf"),
    include_bytes!("../../little-clip-render/assets/fonts/NotoSansMath-Regular.ttf"),
];

/// Supplemental Arabic (including Urdu), Bengali and Devanagari faces (SIL OFL 1.1).
pub static LANGUAGE_FONTS: &[(&str, &[u8])] = &[
    (
        "Noto Sans Arabic",
        include_bytes!("../../little-clip-render/assets/fonts/NotoSansArabic-Regular.ttf"),
    ),
    (
        "Noto Sans Bengali",
        include_bytes!("../../little-clip-render/assets/fonts/NotoSansBengali-Regular.ttf"),
    ),
    (
        "Noto Sans Devanagari",
        include_bytes!("../../little-clip-render/assets/fonts/NotoSansDevanagari-Regular.ttf"),
    ),
];
