use std::{
    fs::File,
    io::{Read, Seek},
    path::Path,
};

use crate::zip_content;

#[derive(Clone, Copy)]
pub(super) enum Package {
    Existing,
    Opc(&'static str),
    OpenDocument,
    LegacySlideshow,
    AbiWord,
    MasterDocument,
    Visio,
}

#[derive(Clone, Copy)]
pub(super) struct Format {
    pub extension: &'static str,
    pub mime: &'static str,
    pub package: Package,
}

const FORMATS: &[Format] = &[
    Format {
        extension: "docx",
        mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
        package: Package::Existing,
    },
    Format {
        extension: "doc",
        mime: "application/msword",
        package: Package::Existing,
    },
    Format {
        extension: "docm",
        mime: "application/vnd.ms-word.document.macroEnabled.12",
        package: Package::Opc("application/vnd.ms-word.document.macroEnabled.main+xml"),
    },
    Format {
        extension: "dotx",
        mime: "application/vnd.openxmlformats-officedocument.wordprocessingml.template",
        package: Package::Opc(
            "application/vnd.openxmlformats-officedocument.wordprocessingml.template.main+xml",
        ),
    },
    Format {
        extension: "dotm",
        mime: "application/vnd.ms-word.template.macroEnabled.12",
        package: Package::Opc("application/vnd.ms-word.template.macroEnabledTemplate.main+xml"),
    },
    Format {
        extension: "odt",
        mime: "application/vnd.oasis.opendocument.text",
        package: Package::Existing,
    },
    Format {
        extension: "abw",
        mime: "application/x-abiword",
        package: Package::AbiWord,
    },
    Format {
        extension: "odm",
        mime: "application/vnd.oasis.opendocument.text-master",
        package: Package::MasterDocument,
    },
    Format {
        extension: "ott",
        mime: "application/vnd.oasis.opendocument.text-template",
        package: Package::OpenDocument,
    },
    Format {
        extension: "vsd",
        mime: "application/vnd.visio",
        package: Package::Visio,
    },
    Format {
        extension: "vdx",
        mime: "application/vnd.visio.xml",
        package: Package::Visio,
    },
    Format {
        extension: "vsdx",
        mime: "application/vnd.ms-visio.drawing",
        package: Package::Visio,
    },
    Format {
        extension: "odg",
        mime: "application/vnd.oasis.opendocument.graphics",
        package: Package::OpenDocument,
    },
    Format {
        extension: "otg",
        mime: "application/vnd.oasis.opendocument.graphics-template",
        package: Package::OpenDocument,
    },
    Format {
        extension: "rtf",
        mime: "application/rtf",
        package: Package::Existing,
    },
    Format {
        extension: "pptx",
        mime: "application/vnd.openxmlformats-officedocument.presentationml.presentation",
        package: Package::Existing,
    },
    Format {
        extension: "ppt",
        mime: "application/vnd.ms-powerpoint",
        package: Package::Existing,
    },
    Format {
        extension: "pptm",
        mime: "application/vnd.ms-powerpoint.presentation.macroEnabled.12",
        package: Package::Opc("application/vnd.ms-powerpoint.presentation.macroEnabled.main+xml"),
    },
    Format {
        extension: "potx",
        mime: "application/vnd.openxmlformats-officedocument.presentationml.template",
        package: Package::Opc(
            "application/vnd.openxmlformats-officedocument.presentationml.template.main+xml",
        ),
    },
    Format {
        extension: "potm",
        mime: "application/vnd.ms-powerpoint.template.macroEnabled.12",
        package: Package::Opc("application/vnd.ms-powerpoint.template.macroEnabled.main+xml"),
    },
    Format {
        extension: "ppsx",
        mime: "application/vnd.openxmlformats-officedocument.presentationml.slideshow",
        package: Package::Opc(
            "application/vnd.openxmlformats-officedocument.presentationml.slideshow.main+xml",
        ),
    },
    Format {
        extension: "ppsm",
        mime: "application/vnd.ms-powerpoint.slideshow.macroEnabled.12",
        package: Package::Opc("application/vnd.ms-powerpoint.slideshow.macroEnabled.main+xml"),
    },
    Format {
        extension: "pps",
        mime: "application/vnd.ms-powerpoint",
        package: Package::LegacySlideshow,
    },
    Format {
        extension: "odp",
        mime: "application/vnd.oasis.opendocument.presentation",
        package: Package::Existing,
    },
    Format {
        extension: "otp",
        mime: "application/vnd.oasis.opendocument.presentation-template",
        package: Package::OpenDocument,
    },
];

pub(super) fn identify(path: &Path) -> Option<Format> {
    let extension = path.extension()?.to_str()?;
    FORMATS
        .iter()
        .copied()
        .find(|format| extension.eq_ignore_ascii_case(format.extension))
}

pub(super) fn has_mime(mime: &str) -> bool {
    FORMATS
        .iter()
        .any(|format| mime.eq_ignore_ascii_case(format.mime))
}

impl Format {
    pub(super) fn isolated(self) -> bool {
        matches!(
            self.package,
            Package::AbiWord | Package::MasterDocument | Package::Visio
        )
    }

    pub(super) fn check_file(self, file: &File) -> Result<(), String> {
        match self.package {
            Package::Existing | Package::LegacySlideshow => Ok(()),
            Package::Opc(_) | Package::OpenDocument => {
                let file = file.try_clone().map_err(|error| error.to_string())?;
                self.check_archive(&mut zip_content::archive_file(file, 64 * 1024 * 1024)?)
            }
            Package::AbiWord | Package::MasterDocument | Package::Visio => {
                Err("This document requires an isolated input check".into())
            }
        }
    }

    pub(super) fn check_archive<R: Read + Seek>(
        self,
        archive: &mut zip::ZipArchive<R>,
    ) -> Result<(), String> {
        let valid = match self.package {
            Package::Opc(content_type) => {
                let bytes = zip_content::entry(archive, "[Content_Types].xml", 256 * 1024)?;
                let xml = std::str::from_utf8(&bytes).map_err(|error| error.to_string())?;
                let document =
                    roxmltree::Document::parse(xml).map_err(|error| error.to_string())?;
                document.root_element().children().any(|node| {
                    node.has_tag_name((
                        "http://schemas.openxmlformats.org/package/2006/content-types",
                        "Override",
                    )) && node.attribute("ContentType") == Some(content_type)
                        && node
                            .attribute("PartName")
                            .and_then(|part| part.strip_prefix('/'))
                            .is_some_and(|part| {
                                archive.by_name(part).is_ok_and(|part| part.is_file())
                            })
                })
            }
            Package::OpenDocument | Package::MasterDocument => {
                zip_content::entry(archive, "mimetype", 128)? == self.mime.as_bytes()
                    && archive
                        .by_name("content.xml")
                        .is_ok_and(|part| part.is_file())
            }
            Package::Visio => self.extension == "vsdx" && super::visio::package(archive)?,
            Package::Existing | Package::LegacySlideshow | Package::AbiWord => false,
        };
        if valid {
            Ok(())
        } else {
            Err(format!(
                "Content does not match the .{} package type",
                self.extension
            ))
        }
    }
}
