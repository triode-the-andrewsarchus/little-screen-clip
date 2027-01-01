//! Shared sort keys, headings and optional preferred widths in points.
//! Group membership and display order live in sorting/category.rs.
macro_rules! fields {
    ($($id:ident => $label:literal $([$width:literal])?),+ $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub(in crate::file_manager) enum Field { $($id),+ }
        impl Field {
            pub fn label(self) -> &'static str {
                match self { $(Self::$id => $label,)+ }
            }
            pub fn width(self) -> f32 {
                match self {
                    $($(Self::$id => $width,)?)+
                    _ => (self.label().len() as f32 * 7.0 + 32.0).max(70.0),
                }
            }
        }
    };
}

fields! {
    Artist => "Artist" [140.0],
    Album => "Album" [140.0],
    Genre => "Genre",
    Duration => "Duration",
    Modules => "Modules",
    Cables => "Cables",
    Rows => "Rows",
    Width => "Width",
    Height => "Height",
    Pixels => "Megapixels",
    Codec => "Codec",
    Title => "Title" [140.0],
    Author => "Author" [140.0],
    Pages => "Pages",
    BrushCount => "Brush count",
    Console => "Console",
    Creator => "Creator",
    Greetings => "Greetings",
    Lore => "Lore entries",
    Nodes => "Nodes",
    Links => "Links",
    Instruments => "Instruments",
    Regions => "Regions",
    TrackStart => "Start time" [186.0],
    TrackEnd => "End time" [186.0],
    Latitude => "Lat" [100.0],
    Longitude => "Lon" [100.0],
    Positions => "Positions",
    Shapes => "Features",
    Rate => "Sample rate",
    Channels => "Channels",
    Fps => "Frame rate",
    Captured => "Captured" [168.0],
    Camera => "Camera" [138.0],
    Focal => "Focal length",
    Market => "Region",
    Maker => "Publisher code",
    Distance => "Distance" [100.0],
    Body => "Body" [112.0],
    Layers => "Layers",
    Language => "Language" [104.0],
    Datasets => "Datasets",
    Shape => "Dimensions" [152.0],
    Elements => "Elements" [116.0],
    Dtype => "Data type" [125.0],
    Forecast => "Forecast time" [174.0],
    Variable => "Variable" [136.0],
    Level => "Level" [130.0],
    Target => "Target" [139.0],
    Exposure => "Exposure",
    Filter => "Filter",
    Telescope => "Telescope" [128.0],
    Pitch => "Pixel pitch" [106.0],
    Wavelength => "Wavelength" [113.0],
    Exposures => "Exposures",
    OpticKind => "Optical format" [128.0],
    Slices => "Slices",
    Frames => "Frames",
    Spacing => "Voxel spacing" [184.0],
    Topics => "Topics",
    Messages => "Messages",
    Bands => "Bands",
    Sender => "Sender" [165.0],
    Subject => "Subject" [172.0],
    Sent => "Sent" [186.0],
    Recipient => "Recipient" [138.0],
    ContactName => "Contact" [140.0],
    Organization => "Organization" [145.0],
    Email => "Email" [164.0],
    Phone => "Phone" [117.0],
    Events => "Events",
    FirstEvent => "First event" [172.0],
    LastEvent => "Last event" [172.0],
    CalendarName => "Calendar" [142.0],
    Cells => "Cells",
    CodeCells => "Code cells",
    Kernel => "Kernel" [112.0],
    Views => "Views",
    Properties => "Properties",
    Formulas => "Formulas",
    BrokenLinks => "Dangling links",
    Words => "Words",
    Slides => "Slides",
    Sheets => "Sheets",
    Columns => "Columns",
    Filename => "Filename",
}
