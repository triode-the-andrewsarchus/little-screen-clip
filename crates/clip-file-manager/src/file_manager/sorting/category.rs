//! Type order, user-visible group names and the metadata applicable to each group.
use super::super::metadata::Field;

// Keep group order and column order explicit. A field has one label and one
// ordering rule even when several groups expose it.
macro_rules! categories {
    ($($id:ident => $label:literal [$($field:ident),*]),* $(,)?) => {
        #[derive(Clone, Copy, Debug, Hash, PartialEq, Eq, PartialOrd, Ord)]
        pub(in crate::file_manager) enum Category { $($id),* }

        impl Category {
            pub fn label(self) -> &'static str {
                match self { $(Self::$id => $label),* }
            }

            pub const fn fields(self) -> &'static [Field] {
                match self { $(Self::$id => &[$(Field::$field),*]),* }
            }

            pub const MAX_FIELDS: usize = {
                let mut max = 0;
                let mut i = 0;
                while i < Self::ALL.len() {
                    let count = Self::ALL[i].fields().len();
                    if count > max { max = count; }
                    i += 1;
                }
                max + Field::UNIVERSAL.len()
            };

            pub const ALL: &[Self] = &[$(Self::$id),*];
        }
    };
}

categories! {
    Folder => "Folders" [],
    Audio => "Audio" [Artist, Album, Genre, Duration, Rate, Channels, Title, AlbumArtist, Track, Disc, Release, OriginalYear, Composer, Lyricist, Producer, Publisher, Isrc, Compilation, Rating, Cover, Lyrics, Codec, Profile, SampleDepth, Bitrate, BpsMode, Layout, Compression, SavedWith, Tempo, MusicalKey, TrackGain, AlbumGain, Integrated, LoudnessRange, TruePeak, DrRating, RootNote, HasLoop, LoopStart, LoopEnd, LoopType, Beats, Tuning, Chapters, Narrator, Series, SeriesIndex, Bookmark, Tracker, TrackerVoices, PatternCount, Orders, Instruments, Samples, Cues, Meter, IntroSilence, Attack, PitchHz, Harmonicity, SampleLufs, SamplePeak, SampleRange],
    Multisample => "Multisamples" [Instruments, Regions, Pads, Samples, Patches, BankNumber, MidiProgram, Instrument, PitchRange, HasLoop, SoundType, Polyphony, Waveform, Filter, Cutoff, Resonance, ResonanceDb, Lfos, Envelopes, ModRoutes, Effects, Arpeggiator, Sequencer],
    Notation => "Music notation & tuning" [Title, Composer, Measures, NoteCount, Parts, Tracks, Meter, KeySignature, PitchRange, Tempo, Degrees, ScaleSpan],
    Daw => "DAW projects" [Tempo, Tracks, Clips, Title, Creator, SavedWith, Meter, Rate, RecordingBits, MediaRefs, PluginCount, MissingMembers, Markers, Automation],
    AudioPatch => "Audio patches" [Nodes, Links, Sheets],
    Preset => "Instrument presets" [Instrument, Vendor, Author, Title, Parameters, Messages, Channels, PluginId, SoundType, Genre],
    Wavetable => "Wavetables" [Cycles, CycleLength, SampleDepth],
    Playlist => "Playlists & streaming" [],
    VcvRack => "VCV Rack" [Modules, Cables, Rows],
    Image => "Images" [Width, Height, Pixels, Captured, Camera, Focal, Resolution, Aspect, Orientation, Make, Lens, Focal35, Aperture, Exposure, Iso, Bias, Program, Metering, Flash, Balance, Kelvin, FocusDistance, Rating, ColorLabel, Copyright, Creator, HasGps, Latitude, Longitude, Altitude, City, Region, Country, Xmp, SavedWith, ColorSpace, ColorDepth, Channels, Density, Dpi, PrintSize, TextureRole, Packing, Tileable, Tangent, Projection, SunAzimuth, SunElevation, PeakLight, Alpha, Compression, Icc, HasProfile, Frames, Duration, Fps, LoopCount, Keyframes, Layers, ViewBox, Paths, Objects, Fonts, RasterImages, Stylesheet, Mipmaps, TextureTarget, TextureFormat, DynamicRange, Lux, Parts, Pages, ChannelNames, WhiteLight],
    CharacterCard => "Character cards" [Title, Creator, Greetings, Lore],
    Workflow => "Workflows" [Nodes, Links],
    Layered => "Layered images" [Layers, Width, Height, Pixels, ColorDepth, ColorSpace, Revision, Saved, Version, Blocks, Resolution, Aspect, Orientation, Channels, Paths, Dpi, PrintSize, Icc, HasProfile, BlendModes, ClippingPath, MaskLayers],
    VectorDesign => "Vector design" [Artboards, Pages, Paths, Objects, Layers, DrawingRecords, PaperWidth, PaperHeight, Title, Revision, Saved, Version, Components, LayoutFonts, Swatches, Styles, Frames],
    PageLayout => "Page layouts" [Pages, PaperWidth, PaperHeight, Layers, Links, Revision, Saved, Version, Frames, Spreads, LayoutFonts, Swatches, Styles],
    Sprite => "Sprite projects" [Frames, Duration, Width, Height, Layers, Resolution, Aspect, Orientation, Fps, Pixels],
    ColorProfile => "Color profiles" [ColorSpace, DeviceClass, Pcs, Version, Icc],
    Lut => "LUTs" [Grid, Title, Colors, DomainMin, DomainMax, LutType, LutInput, LutOutput],
    Palette => "Palettes" [Colors, Title, MediaFormat],
    Brushes => "Brushes" [BrushCount, BrushEngine],
    Embroidery => "Embroidery" [Stitches, ThreadChanges, PatternWidth, PatternHeight, ThreadLength, Stops],
    AnalysisSession => "Analysis sessions" [Duration, Sources, Equations],
    Oscilloscope => "Oscilloscope captures" [Duration, Rate, Channels, Samples, Hardware, Segments, Units, ChannelNames],
    PowerRecording => "Power recordings" [Duration, Rate, Channels, Samples, Hardware, Units, ChannelNames],
    RfSweep => "RF measurements" [LowHz, HighHz, Bandwidth, Points, Ports, MediaFormat, Version],
    LogicCapture => "Logic captures" [Duration, Rate, Channels, MediaFormat, ChannelNames],
    PacketCapture => "Packet captures" [Packets, Duration, TrackStart, TrackEnd, PacketRate, DataRate, TcpShare, UdpShare, IcmpShare, DnsShare, HttpShare, TlsShare, Endpoints, Flows, Dropped, OsDrops, Interface, LinkType, MediaFormat, PrefixFrames, Requests, HttpErrors, BodyBytes],
    CanCapture => "CAN logs" [Messages, Duration, CanIds, Channels, Errors, Baud, Signals, MediaFormat, PrefixFrames],
    PulseSignals => "Infrared and Sub-GHz captures" [Frequency, Protocol, Signals, Duration, Pulses, Hardware, MediaFormat],
    TagCapture => "NFC and RFID" [Protocol, MediaFormat, Version, Rows, KnownBytes, Frames, Samples],
    OneWire => "1-Wire" [Protocol, MediaFormat, Version, KnownBytes, Rows],
    RadioProgramming => "Radio programming" [Channels, Hardware, Protocol, LowHz, HighHz, CloneRecords, MediaFormat],
    Flowgraph => "Signal flowgraphs" [Title, Rate, Blocks, Links, MediaFormat, Version],
    IqCapture => "SDR recordings" [Duration, Rate, Frequency, Channels, Samples, Encoding, Hardware, Captured, Annotations, Snr],
    Video => "Video" [Duration, Width, Height, Codec, Fps, Resolution, Aspect, MediaFormat, DisplayAspect, PixelAspect, VideoBps, Bitrate, Cadence, Frames, ColorDepth, Chroma, Profile, Primaries, Transfer, ColorSpace, Scan, VideoStreams, AudioTracks, AudioCodec, Channels, Layout, Rate, AudioLanguages, SubtitleTracks, SubtitleLanguages, SubtitleCodecs, Chapters, Timecode, Title, Show, Episode, Captured, Projection, StereoMode, Cuts, ShotLength, MotionScore, ActiveAspect, Bars, Speech, Pixels, Orientation],
    Subtitle => "Subtitles" [Cues, Duration, Language, MediaFormat],
    Scene => "3D models" [Vertices, Faces, Triangles, Points, Objects, Nodes, Materials, Joints, Cameras, Photos, Scans, Version, MediaFormat, Textures, TextureRam, SpanX, SpanY, SpanZ, BoxVolume, Longest, Topology, Units, UpAxis, Handedness, Rigged, Clips, Duration, MorphTargets, VertexColors, UvSets, Tangents, LevelCount, FirstMaterial, ShadingModel, Roughness, Metalness, Emission, Opacity, Ior, Transmission, Subsurface, Clearcoat, CoatRoughness, Sheen, SheenRoughness, Anisotropy, AnisotropyAngle, Specular, BumpScale, AoStrength, EmissiveColor, BaseColor, ScatterColor, ScatterRadius, SheenColor, SpecularColor, NormalMap, TwoSided, ClosedEdges, NonManifold, OpenEdges, Degenerate, Flipped, SelfCrossing, SurfaceArea, SolidVolume, CentroidX, CentroidY, CentroidZ, ViewportLevels, RenderLevels, ShDegree, PackedSplat, SplatRadius, MeanRadius, MedianRadius, MinScale, MaxScale, MeanAlpha, MeanRgb, PointDensity, Crs, FirstReturns, SurveyCount, GpsMinimum, GpsMaximum, GpsSpan, FirstShare, LastShare, GroundShare, TallPlants, BuildingsShare, MinIntensity, MaxIntensity, MeanIntensity, BuildItems, Printer, Filament, Layers, LayerHeight, PrintTime, Infill, NozzleC, BedC, FilamentLength, MaterialVolume, MassG, Spools, FilamentColors],
    Material => "Materials" [Materials, Textures, FirstMaterial, Roughness, Shininess, ShadingModel, Metalness, Opacity, Ior, Clearcoat, CoatRoughness, Sheen, Anisotropy, BumpScale, HeightGain, EmissiveColor, BaseColor, SpecularColor, NormalMap, HeightMap],
    Motion => "Motion capture" [Frames, Joints, Duration, Fps, Channels],
    Fabrication => "Additive manufacturing" [Layers, LayerHeight, PrintTime, Slicer, Printer, Filament, Exposure, Width, Height, SpanX, SpanY, SpanZ, Infill, NozzleC, BedC, FilamentLength, MaterialVolume, MassG, Spools, FilamentColors, BottomExposure, BottomLayers, LiftSpeed, RetractSpeed, Resolution, Pixels, Aspect, Orientation],
    Laser => "Laser fabrication" [Layers, EnabledLayers, Engraving, Vectors, Bitmaps],
    Cad => "CAD" [MediaFormat, CadSystem, Units, Solids, Faces, Edges, Components, StructDepth, FirstMaterial, Parameters, Sheets, Layers, Datums, Project, CadSchema, Entities, Storeys, Spaces, Walls, Doors, Windows, Slabs, Fasteners, Latitude, Longitude, Author, Authored, Version, Shapes, Bodies, Threaded, MaterialDensity, MassG, FinishRa, PartNumber, Revision, Models, SurfaceArea, SolidVolume, CentroidX, CentroidY, CentroidZ, Inertia1, Inertia2, Inertia3, ExtentX, ExtentY, ExtentZ],
    Font => "Fonts" [FontFamily, Style, Weight, Glyphs, Faces, Height, PostScript, FontWidth, MediaFormat, IsVariable, AxisCount, AxisNames, LayoutFeatures, FeatureTags, Coverage, LayoutScripts, Version, Designer, Vendor, License, LicenseUrl],
    Gps => "GPS tracks" [Distance, Duration, TrackStart, TrackEnd, Latitude, Longitude, Positions, MovingTime, MeanSpeed, Pace, TopSpeed, Ascent, Descent, MinElevation, MaxElevation, Sport, MeanHeart, MaxHeart, MeanCadence, MeanPower, Calories, West, East, South, North, StartPlace, EndPlace, Crs, Shapes],
    VectorMap => "Vector maps" [Shapes, Layers, Positions, Latitude, Longitude, West, East, South, North, Crs, Distance, TrackStart, TrackEnd, Duration],
    RasterMap => "Raster maps" [Width, Height, Bands, Pixels, Resolution, Crs, Aspect, Orientation],
    Orbit => "Orbital trajectories" [Body, TrackStart, TrackEnd, Positions, Duration],
    Pcb => "PCB layouts" [BoardWidth, BoardHeight, Copper, Components, Vias, Nets, Thickness, Pins, Boards, Title, Version, MediaFormat, BoardArea, Smd, ThroughHole, BomLines, BlindVias, BuriedVias, TraceLength, Narrowest, TraceRule, Clearance, Finish],
    Schematic => "Schematics" [Components, Nets, Wires, Sheets, Title, Version, MediaFormat, Symbols],
    Component => "Component libraries" [Footprints, Symbols, Components, Pins, PadCount, Title, Version, MediaFormat],
    Artwork => "Manufacturing artwork" [Layer, Copper, Layers, Units, Apertures, ToolCount, Holes, Components, BoardWidth, BoardHeight, Thickness, Boards, Nets, Vias, Footprints, Commands, PackageCount, Title, Version, MediaFormat, TraceRule, Clearance, Finish],
    Circuit => "Circuit simulations" [Analysis, Components, Nodes, Models, Subcircuits, Parameterized, Variables, Points, Traces, Wires, Commands, Title, MediaFormat],
    Chip => "IC layouts" [Cells, Layers, Components, Nets, Pins, Vias, Title, Version, MediaFormat],
    EdaProject => "EDA projects" [Boards, Sheets, PackageCount, Layers, Components, Vias, NetClasses, Symbols, Footprints, Title, Version, MediaFormat, TraceRule, Clearance],
    Array => "Scientific arrays" [Datasets, Shape, Elements, Dtype, Variables, ArrayBytes, Rank, DatasetNames, AxisNames, Units, TimeSteps, TrackStart, TrackEnd, South, North, West, East, Compression],
    Weather => "Weather data" [Forecast, Variable, Level, Width, Height, Datasets],
    Astronomy => "Astronomical images" [Target, Exposure, Filter, Telescope, Captured, Width, Height, Resolution, RightAscension, Declination, Integration, StackCount, Focal, FNumber, Instrument, SensorTemp, CameraGain, CameraOffset, ElectronGain, Binning, PixelScale, Wcs, Pixels, Aspect, Orientation],
    Optical => "Optical data" [OpticKind, Width, Height, Wavelength, Pitch, Exposures, Resolution, Pixels, Aspect, Orientation],
    Sensor => "Sensor recordings" [Duration, TrackStart, Topics, Messages],
    Medical => "Medical imaging" [Width, Height, Slices, Spacing, Frames, Modality, Thickness, ScannerMaker, ScannerModel, MagnetStrength, Kvp, TubeCurrent, PatientId, PatientSex, PatientAge, StudyDate, StudyTime, StudyDescription, SeriesDescription, BodyPart, Contrast],
    Spreadsheet => "Spreadsheets" [Sheets, Rows, Columns, Formulas, Website, Title, Author, Language, SavedWith, Subject, Keywords, Authored, Saved, Revision, EditTime, Encrypted, SignaturePart, SheetNames, FilledCells, WorkbookCells, Charts, Delimiter, HeaderHint],
    Table => "Tabular datasets" [Rows, Columns, Batches],
    Database => "Databases" [Tables, Indexes, Views, Rows],
    Model => "AI models" [Architecture, Parameters, Quantization, Tensors, Nodes, ContextTokens, AttentionHeads, Layers, EmbeddingSize, Vocabulary],
    Diagram => "Diagrams" [DiagramFamily, Renderer, Pages, Nodes, Links, LayoutDirection, Subgraphs, Participants, Entities, Tables, Signals, Connectors, Cables, Elements, Strokes, Masters],
    Book => "Books, comics & PDFs" [Title, Author, Pages, Language, Chapters, Publisher, BookId, TocDepth, Illustrations, TextLayer, Series, Issue, ComicVolume, Writer, Penciller, Colorist, Letterer, CoverArtist, Imprint, AgeRating],
    Presentation => "Presentations" [Title, Author, Slides, Words, Language, SavedWith, Website, TextChars, NonSpaces, Reading, Subject, Keywords, Authored, Saved, Revision, EditTime, Encrypted, SignaturePart, HiddenSlides, Aspect, SlideTheme, SpeakerNotes, MediaClips],
    Mail => "Email" [Sender, Subject, Sent, Recipient, Recipients, Cc, Received, HasAttachments, Attachments, AttachmentSize, AttachmentTypes, ReplyTo, Messages],
    Contact => "Contacts" [ContactName, Organization, Email, Phone, Contacts],
    Calendar => "Calendars" [FirstEvent, LastEvent, Events, CalendarName, Tasks],
    Sidecar => "Metadata sidecars" [],
    Document => "Office documents" [Title, Author, Pages, Words, Language, SavedWith, Version, Website, TextChars, NonSpaces, Reading, Subject, Keywords, Authored, Saved, Revision, EditTime, Encrypted, SignaturePart],
    Handwriting => "Handwritten notebooks" [Pages],
    Notebook => "Notebooks" [Cells, CodeCells, Language, Kernel, RawCells, MarkdownCells, Figures, Execution, Executed],
    Base => "Knowledge bases" [Views, Properties, Formulas],
    Canvas => "Canvases" [Nodes, Links, BrokenLinks],
    Web => "Web pages & shortcuts" [Title, Website, Scheme, Language, Links],
    Bibliography => "Bibliographies" [References, Earliest, Latest, WithDoi],
    Genealogy => "Genealogy" [People, Families, Sources],
    Text => "Text & code" [Language, Lines, Words, Reading, NonBlank, Blank, Encoding, Bom, Endings, IndentStyle, IndentSize, MaxColumns, HasShebang, LogEntries, FirstLog, LastLog, Warnings, Errors, CodeLines, CommentLines, CodeMarkers, Complexity, Functions, TypeDecls, Exports, Tests, Assertions, Imports, DocRatio, StructRoot, Nodes, StructKeys, StructDepth, SchemaUri, SchemaCheck, FrontMatter, FrontKeys],
    Chess => "Chess" [WhitePlayer, BlackPlayer, WhiteElo, BlackElo, GameResult, Tournament, EventDate, Eco, Plies],
    Cartridge => "Game ROMs" [Console, Title, Market, Maker],
    World => "Game worlds" [Title, Version, Regions, Chunks, MediaFormat, SpawnX, SpawnZ, GameMode, Generator, Seed, WorldDimensions, PackId, PackVersion, MinEngine, Resources, Unpacked],
    Level => "Level geometry" [MediaFormat, Title, Entities, Vertices, Faces, Shape, Regions, Resources, BlockVolume, BlockPalette, BlockEntities, GameEngine, Version, BrushCount, LightmapScale, BakedLights, CollisionHulls, PhysicsSolids, NavAreas, NavSurface, RootNode, Dependencies],
    GameResource => "Game resources" [MediaFormat, Title, Resources, Maps, Unpacked, Version, GameMode, Generator, Seed, SpawnX, SpawnZ, WorldDimensions, PackId, PackVersion, MinEngine, GameEngine, ShaderName, SurfaceProp, EngineVersion, Dependencies, Platforms, Plugins, GameGraphics, GameSounds, Models],
    Application => "Applications & packages" [PackageName, Version, BuildNumber, Architecture, InstalledSize, License, Vendor, Description, Dependencies, MinimumOs],
    Firmware => "Firmware & boot files" [],
    Diagnostics => "Profiles & crash dumps" [],
    Disk => "Filesystem images" [Filesystem, Partitions, VolumeName, Capacity, BlockSize, MediaFormat, Allocated, PartitionTable, Bootable, EfiPartition, ElTorito],
    VirtualDisk => "Virtual disks" [Capacity, BlockSize, MediaFormat, Allocated, Allocation, Version, HardwareVersion, Snapshots],
    Vm => "VM definitions" [Title, Guest, Cpus, Memory, Systems, HardwareVersion, Snapshots],
    Archive => "Archives" [PackageCount, Unpacked, Ratio, Directories, Compression, Encrypted, Cipher, Multipart, SolidArchive, Integrity, HasComment, ArchiveComment],
    Torrent => "Torrents" [ContentName, Payload, PackageCount, PieceSize, Pieces, MediaFormat, TrackerOrigin, TrackerTiers, Private, TorrentCreated, SavedWith, InfoSha1, InfoSha256],
    Binary => "Binary files" [],
    Other => "Other files" [],
    System => "System interfaces" [],
}
