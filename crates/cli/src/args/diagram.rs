use std::{ffi::OsString, path::PathBuf};

use clap::ValueEnum;
use model_workbench::{ActionLane, Diagnostic, DiagramDetail};

use super::{input, required, text};
use crate::diagram::Request;

#[derive(Default)]
pub(super) struct DiagramFlags {
    path: Option<PathBuf>,
    style_source: Option<PathBuf>,
    lanes: Vec<ActionLane>,
    caption: Option<String>,
    detail: Option<DiagramDetail>,
}

impl DiagramFlags {
    pub(super) fn parse(
        &mut self,
        flag: &OsString,
        args: &mut impl Iterator<Item = OsString>,
    ) -> Result<bool, Diagnostic> {
        match flag.to_str() {
            Some("--mermaid") if self.path.is_none() => {
                self.path = Some(required(args, "--mermaid")?.into());
            }
            Some("--diagram-style") if self.style_source.is_none() => {
                self.style_source = Some(required(args, "--diagram-style")?.into());
            }
            Some(flag) if self.caption.is_none() && flag.starts_with("--caption=") => {
                self.caption = Some(flag["--caption=".len()..].to_owned());
            }
            Some("--caption") if self.caption.is_none() => {
                self.caption = Some(text(args, "--caption")?);
            }
            Some("--diagram-detail") if self.detail.is_none() => {
                self.detail = Some(match text(args, "--diagram-detail")?.as_str() {
                    "explained" => DiagramDetail::Explained,
                    "full" => DiagramDetail::Full,
                    _ => return Err(input("--diagram-detail requires explained or full")),
                });
            }
            Some("--lane") => {
                self.push_lane(lane(&text(args, "--lane")?)?)?;
            }
            _ => return Ok(false),
        }
        Ok(true)
    }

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

    pub(super) fn finish(self) -> Result<Option<Request>, Diagnostic> {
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
    /// Select how much state to draw.
    #[arg(long = "diagram-detail", value_enum)]
    detail: Option<Detail>,
}

#[derive(Clone, Copy, ValueEnum)]
enum Detail {
    Explained,
    Full,
}

impl TryFrom<DiagramArguments> for DiagramFlags {
    type Error = Diagnostic;

    fn try_from(arguments: DiagramArguments) -> Result<Self, Diagnostic> {
        let mut flags = Self {
            path: arguments.path,
            style_source: arguments.style_source,
            lanes: Vec::with_capacity(arguments.lanes.len()),
            caption: arguments.caption,
            detail: arguments.detail.map(|detail| match detail {
                Detail::Explained => DiagramDetail::Explained,
                Detail::Full => DiagramDetail::Full,
            }),
        };
        for lane in arguments.lanes {
            flags.push_lane(lane)?;
        }
        Ok(flags)
    }
}

/// Parse `ACTION=FROM:TO`.
pub(crate) fn lane(spec: &str) -> Result<ActionLane, Diagnostic> {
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
