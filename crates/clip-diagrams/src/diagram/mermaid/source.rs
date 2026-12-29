//! Typed, layout-free Mermaid facts for background source indexing.
//! Rendering and resource resolution stay in the disposable diagram worker.
pub use super::gantt::gantt_lines;
pub use merman::model::{SemanticDiagramModel as Model, families};
use merman::{OperationControl, SemanticParser};
use std::time::Duration;

/// Parse the revision with the same grammar as the SVG renderer.
pub fn parse(source: &str) -> Result<Model, String> {
    let input = super::gantt::defaults(source);
    let mut model = read(&input)?;
    if let Some(copy) = super::gantt::ordered(&input, &model)
        && let (Model::Gantt(original), Model::Gantt(resolved)) = (&mut model, read(&copy)?)
    {
        // Keep spans, dependency order and raw tokens from the authored lines.
        for (job, actual) in original.tasks.iter_mut().zip(resolved.tasks) {
            if job.id != actual.id {
                return Err("Task identity changed during date resolution.".into());
            }
            job.start_ms = actual.start_ms;
            job.end_ms = actual.end_ms;
            job.render_end_ms = actual.render_end_ms;
            job.processed = actual.processed;
        }
    }
    Ok(model)
}

pub(super) fn read(source: &str) -> Result<Model, String> {
    let control = OperationControl::new().with_deadline(Duration::from_secs(1));
    let diagram = SemanticParser::new()
        .parse_diagram_controlled_sync(source, &control)
        .map_err(|error| error.to_string())?
        .map_err(|error| error.to_string())?;
    Ok(diagram.model)
}
