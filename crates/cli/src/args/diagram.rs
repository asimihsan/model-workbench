use std::path::PathBuf;

use clap::ValueEnum;
use model_workbench::{ActionLane, Diagnostic, DiagramDetail};

use super::input;
use crate::diagram::Request;

pub(crate) struct DiagramFlags {
    path: Option<PathBuf>,
    style_source: Option<PathBuf>,
    lanes: Vec<ActionLane>,
    caption: Option<String>,
    detail: Option<DiagramDetail>,
}

impl DiagramFlags {
    fn push_lane(&mut self, lane: ActionLane) -> Result<(), Diagnostic> {
        if self.lanes.iter().any(|known| known.action == lane.action) {
            return Err(input(format!("--lane repeats action {}", lane.action)));
        }
        self.lanes.push(lane);
        Ok(())
    }

    pub(super) fn is_used(&self) -> bool {
        self.path.is_some()
            || self.style_source.is_some()
            || !self.lanes.is_empty()
            || self.caption.is_some()
            || self.detail.is_some()
    }

    pub(crate) fn finish(self) -> Result<Option<Request>, Diagnostic> {
        let Self {
            path,
            style_source,
            lanes,
            caption,
            detail,
        } = self;
        if path.is_none() {
            let drawing_flag = [
                (!lanes.is_empty(), "--lane"),
                (style_source.is_some(), "--diagram-style"),
                (caption.is_some(), "--caption"),
                (detail.is_some(), "--diagram-detail"),
            ]
            .into_iter()
            .find_map(|(given, flag)| given.then_some(flag));
            if let Some(flag) = drawing_flag {
                return Err(input(format!("{flag} requires --mermaid")));
            }
        }
        Ok(path.map(|path| Request {
            path,
            style_source,
            lanes,
            caption,
            detail: detail.unwrap_or_default(),
        }))
    }
}

#[derive(clap::Args)]
#[command(next_help_heading = "Diagram options")]
pub(super) struct DiagramArguments {
    #[command(flatten)]
    drawing: DrawingArguments,
    /// Select how much state to draw.
    #[arg(long = "diagram-detail", value_enum)]
    detail: Option<Detail>,
}

#[derive(clap::Args)]
#[command(next_help_heading = "Diagram options")]
pub(crate) struct DrawingArguments {
    /// Write a Mermaid witness diagram.
    #[arg(long = "mermaid", value_name = "PATH")]
    path: Option<PathBuf>,
    /// Read project terms and labels from this style file.
    #[arg(long = "diagram-style", value_name = "FILE")]
    style_source: Option<PathBuf>,
    /// Assign an action to participants. Repeat for more actions.
    #[arg(long = "lane", value_name = "ACTION=FROM:TO", value_parser = lane)]
    lanes: Vec<ActionLane>,
    /// Set the diagram's title. Use --caption=TEXT for a flag-like title.
    #[arg(long, value_name = "TEXT")]
    caption: Option<String>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Detail {
    Explained,
    Full,
}

impl TryFrom<DiagramArguments> for DiagramFlags {
    type Error = Diagnostic;

    fn try_from(arguments: DiagramArguments) -> Result<Self, Diagnostic> {
        let mut flags = Self::try_from(arguments.drawing)?;
        flags.detail = arguments.detail.map(|detail| match detail {
            Detail::Explained => DiagramDetail::Explained,
            Detail::Full => DiagramDetail::Full,
        });
        Ok(flags)
    }
}

impl TryFrom<DrawingArguments> for DiagramFlags {
    type Error = Diagnostic;

    fn try_from(arguments: DrawingArguments) -> Result<Self, Diagnostic> {
        let mut flags = Self {
            path: arguments.path,
            style_source: arguments.style_source,
            lanes: Vec::with_capacity(arguments.lanes.len()),
            caption: arguments.caption,
            detail: None,
        };
        for lane in arguments.lanes {
            flags.push_lane(lane)?;
        }
        Ok(flags)
    }
}

/// Parse `ACTION=FROM:TO`.
fn lane(spec: &str) -> Result<ActionLane, Diagnostic> {
    let malformed = || input(format!("--lane requires ACTION=FROM:TO, got {spec:?}"));
    let (action, route) = spec.split_once('=').ok_or_else(malformed)?;
    let (from, to) = route.split_once(':').ok_or_else(malformed)?;
    let [action, from, to] = [action, from, to].map(str::trim);
    if action.is_empty() || from.is_empty() || to.is_empty() || to.contains(':') {
        return Err(malformed());
    }
    Ok(ActionLane {
        action: action.to_owned(),
        from: from.to_owned(),
        to: to.to_owned(),
    })
}
