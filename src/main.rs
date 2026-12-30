mod compare;

use git_disk_detective::{git, report, scan, types::Report};
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Write},
    path::PathBuf,
    process::ExitCode,
};

const HELP: &str = concat!("git-disk-detective ", env!("CARGO_PKG_VERSION"), "\n\
Usage: git-disk-detective <REPO> [--output text|json|html]\n\
       git-disk-detective --compare BEFORE.json AFTER.json [--include-ref-targets]\n\
\n\
Scan the explicit repository's local Git metadata and estimate reachability from enumerated refs.\n\
The agent scope is refs/codex/turn-diffs and descendants. Reports do not estimate recoverable space.\n\
No repository discovery, downloads, object contents, or cleanup.\n\
Exit 0: report generated (some estimates may be unavailable); 2: invalid input or setup failure.\n");

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Output {
    Text,
    Json,
    Html,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Options {
    Help,
    Version,
    Compare {
        before: PathBuf,
        after: PathBuf,
        include_ref_targets: bool,
    },
    Inspect { repository: PathBuf, output: Output },
}

fn parse<I>(args: I) -> Result<Options, &'static str>
where
    I: IntoIterator<Item = OsString>,
{
    let mut args = args.into_iter();
    let first = args
        .next()
        .ok_or("provide an explicit repository path; use --help for usage")?;
    if first == "--help" || first == "-h" || first == "--version" || first == "-V" {
        if args.next().is_some() {
            return Err("help and version options take no arguments");
        }
        return Ok(if first == "--help" || first == "-h" {
            Options::Help
        } else {
            Options::Version
        });
    }
    if first == "--compare" {
        let mut path = || {
            args.next()
                .filter(|s| !s.is_empty() && !s.to_str().is_some_and(|s| s.starts_with('-')))
                .map(PathBuf::from)
                .ok_or("--compare requires BEFORE.json AFTER.json")
        };
        let before = path()?;
        let after = path()?;
        let include_ref_targets = match args.next() {
            None => false,
            Some(flag) if flag == "--include-ref-targets" && args.next().is_none() => true,
            _ => return Err("--compare takes two snapshot files and optional --include-ref-targets"),
        };
        return Ok(Options::Compare {
            before,
            after,
            include_ref_targets,
        });
    }
    if first.is_empty() || first.to_str().is_some_and(|arg| arg.starts_with('-')) {
        return Err("expected a repository path before options");
    }

    let mut output = Output::Text;
    if let Some(flag) = args.next() {
        if flag != "--output" {
            return Err("only --output text|json|html may follow the repository path");
        }
        output = match args.next().as_deref().and_then(OsStr::to_str) {
            Some("text") => Output::Text,
            Some("json") => Output::Json,
            Some("html") => Output::Html,
            _ => return Err("--output requires text, json, or html"),
        };
    }
    if args.next().is_some() {
        return Err("unexpected additional arguments");
    }

    Ok(Options::Inspect {
        repository: PathBuf::from(first),
        output,
    })
}

fn render(options: Options) -> Result<String, &'static str> {
    let (path, output) = match options {
        Options::Compare {
            before,
            after,
            include_ref_targets,
        } => {
            return compare::files(&before, &after, include_ref_targets)
        }
        Options::Help => return Ok(HELP.to_owned()),
        Options::Version => {
            return Ok(format!(
                "git-disk-detective {}\n",
                env!("CARGO_PKG_VERSION")
            ))
        }
        Options::Inspect { repository, output } => (repository, output),
    };
    // Module error messages are not echoed in the CLI. Diagnostics from Git or
    // the host filesystem can contain private repository and ref names.
    let selected = scan::scan(&path).map_err(|_| {
        "Could not inventory the requested local repository. Check the path, scan limits and supported metadata layout."
    })?;
    let git = git::collect(&selected.git_dir).map_err(|_| {
        "Could not obtain local Git counts. Check Git and see the supported repository/configuration requirements."
    })?;
    let report = Report {
        schema_version: 1,
        storage: selected.storage,
        git,
    };
    let result = match output {
        Output::Text => report::render_text(&report),
        Output::Html => report::render_html(&report),
        Output::Json => report::render_json(&report).map_err(|_| "Could not encode the report.")?,
    };
    Ok(result)
}

fn run() -> Result<(), &'static str> {
    let options = parse(env::args_os().skip(1))?;
    let mut result = render(options)?;
    if !result.ends_with('\n') {
        result.push('\n');
    }
    match io::stdout().lock().write_all(result.as_bytes()) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::BrokenPipe => Ok(()),
        Err(_) => Err("Could not write the report."),
    }
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("git-disk-detective: {error}");
            ExitCode::from(2)
        }
    }
}

#[cfg(test)]
#[path = "main_tests.rs"]
mod tests;
