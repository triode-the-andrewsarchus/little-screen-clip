//! Link the bundled Sublime grammars with Syntect's defaults once per build.
//! The same ordered definitions are re-exported by the library.
use std::{env, error::Error, path::PathBuf};
use syntect::{
    dumps::dump_to_uncompressed_file,
    parsing::{SyntaxDefinition, SyntaxSet},
};

include!("src/syntax/definitions.rs");

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=src/syntax");
    let out = PathBuf::from(env::var("OUT_DIR")?);
    for (newlines, file) in [(true, "lines.packdump"), (false, "fragments.packdump")] {
        let defaults = if newlines {
            SyntaxSet::load_defaults_newlines()
        } else {
            SyntaxSet::load_defaults_nonewlines()
        };
        let mut builder = defaults.into_builder();
        for source in [
            CAPNP_SUBLIME_SYNTAX,
            CONFIG_SUBLIME_SYNTAX,
            TYPESCRIPT_SUBLIME_SYNTAX,
            JSON5_SUBLIME_SYNTAX,
        ]
        .into_iter()
        .chain(DIAGRAM_SYNTAX_DEFINITIONS.iter().copied())
        {
            builder.add(SyntaxDefinition::load_from_str(source, newlines, None)?);
        }
        // SyntaxSet already stores compressed contexts for lazy loading.
        dump_to_uncompressed_file(&builder.build(), out.join(file))?;
    }
    Ok(())
}
