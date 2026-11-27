//! Command-line interface: `ideaforge <command>`.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::builder::PossibleValuesParser;
use clap::{Args, Parser, Subcommand};

use ideaforge::config::{BACKENDS, DEFAULT_HOME, SOURCES, config_path, env, load_settings, save_settings};
use ideaforge::errors::RunError;
use ideaforge::http::Ureq;
use ideaforge::ledger::Ledger;
use ideaforge::llm::{Script, make_llm};
use ideaforge::pipeline::Lab;
use ideaforge::profile::{Profile, ask_profile, list_profiles, load_profile, save_profile, split_list};
use ideaforge::report::write_outputs;
use ideaforge::scoring::fmt_score;
use ideaforge::search::{SearchHub, build_sources};
use ideaforge::{VERSION, demo};

const EXIT_PAUSED: u8 = 3;

/// The real HTTP client has no state, so one shared instance is enough.
static HTTP: Ureq = Ureq;

#[derive(Parser)]
#[command(name = "ideaforge", version = VERSION, about = "An evidence-first lab that tries to kill business ideas before you build them.")]
struct Cli {
    /// Workspace folder (default: $IDEAFORGE_HOME or ./ideaforge-data)
    #[arg(long, global = true)]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Args)]
struct RunOpts {
    /// Profile name
    #[arg(long, default_value = "default")]
    profile: String,
    /// Override the backend for this run
    #[arg(long, value_parser = PossibleValuesParser::new(BACKENDS))]
    backend: Option<String>,
    /// Most ideas to generate
    #[arg(long)]
    max_ideas: Option<usize>,
}

#[derive(Subcommand)]
enum Command {
    /// Guided start: create your founder profile and settings
    Init {
        /// Profile name
        #[arg(long, default_value = "default")]
        profile: String,
        /// Read the profile from a JSON file instead of asking
        #[arg(long)]
        from_file: Option<PathBuf>,
        /// LLM backend
        #[arg(long, value_parser = PossibleValuesParser::new(BACKENDS))]
        backend: Option<String>,
        /// Model name for the backend
        #[arg(long)]
        model: Option<String>,
        /// Comma-separated search sources: paste, hn, reddit, searxng, brave, tavily, trends
        #[arg(long)]
        sources: Option<String>,
    },
    /// Invent new ideas from trends and your profile
    Invent {
        #[command(flatten)]
        opts: RunOpts,
    },
    /// Dig for pains inside a niche you name
    Dig {
        /// The niche (default: the profile's area of interest)
        text: Vec<String>,
        #[command(flatten)]
        opts: RunOpts,
    },
    /// Bring your own idea and let the lab try to kill it
    Validate {
        /// Your idea
        #[arg(required = true)]
        text: Vec<String>,
        #[command(flatten)]
        opts: RunOpts,
    },
    /// Continue a paused or failed run
    Resume {
        /// Run id (default: the newest unfinished run)
        run_id: Option<String>,
        /// Override the backend
        #[arg(long, value_parser = PossibleValuesParser::new(BACKENDS))]
        backend: Option<String>,
    },
    /// List runs and ideas
    Status,
    /// Rebuild the dashboard, briefs and plan
    Report,
    /// Show which search sources are ready
    Sources,
    /// Run an offline demo with made-up data
    Demo {
        /// Rebuild an existing demo folder
        #[arg(long)]
        force: bool,
    },
}

fn home_dir(home: Option<PathBuf>) -> PathBuf {
    home.or_else(|| env("IDEAFORGE_HOME").map(PathBuf::from)).unwrap_or_else(|| PathBuf::from(DEFAULT_HOME))
}

fn open_lab(home: &Path, script: Option<Script>, backend: Option<String>) -> Result<Lab<'static>, RunError> {
    let mut settings = load_settings(home)?;
    if let Some(b) = backend {
        settings.backend = b;
    }
    settings.check()?;
    let hub =
        SearchHub::new(build_sources(&settings, home, &HTTP), home.join("cache"), settings.rate_limit_seconds.clone(), settings.cache_days);
    let llm = make_llm(&settings, script);
    let ledger = Ledger::open(&home.join("ledger.db"))?;
    Ok(Lab::new(home.to_path_buf(), settings, llm, hub, ledger))
}

fn profile_line(p: &Profile) -> String {
    p.describe().replace('\n', " · ")
}

fn finish(lab: &Lab, profile: Option<&Profile>) -> Result<(), RunError> {
    let written = write_outputs(&lab.ledger, &lab.home.join("out"), &profile.map(profile_line).unwrap_or_default())?;
    println!("\nOutputs:");
    for (key, path) in written {
        println!("  {key:<10} {}", path.display());
    }
    Ok(())
}

// --------------------------------------------------------------- commands

fn cmd_init(
    home: &Path,
    name: &str,
    from_file: Option<PathBuf>,
    backend: Option<String>,
    model: Option<String>,
    sources: Option<String>,
) -> Result<u8, RunError> {
    let profile = match from_file {
        Some(path) => {
            let mut v: serde_json::Value =
                serde_json::from_str(&fs::read_to_string(&path).map_err(|e| RunError::Invalid(format!("{}: {e}", path.display())))?)?;
            v["name"] = name.into();
            Profile::from_value(v)?
        }
        None => ask_profile(name, &mut io::stdin().lock(), &mut io::stdout())?,
    };
    let path = save_profile(home, &profile)?;
    let mut settings = load_settings(home)?;
    if let Some(b) = backend {
        settings.backend = b;
    }
    if let Some(m) = model {
        settings.model = Some(m);
    }
    if let Some(s) = sources {
        settings.sources = split_list(&s);
    }
    settings.check()?;
    save_settings(home, &settings)?;
    fs::create_dir_all(home.join("paste"))?;
    println!("Saved profile '{}' to {}", profile.name, path.display());
    println!("Settings: backend={} model={} sources={}", settings.backend, settings.model_name(), settings.sources.join(","));
    println!("Paste search results you collect by hand into {} (one entry per paragraph).", home.join("paste").display());
    println!("Next: ideaforge invent | ideaforge dig \"<niche>\" | ideaforge validate \"<your idea>\"");
    Ok(0)
}

fn cmd_run(home: &Path, mode: &str, text: &[String], opts: RunOpts) -> Result<u8, RunError> {
    let profile = load_profile(home, &opts.profile)?;
    let mut lab = open_lab(home, None, opts.backend)?;
    if let Some(n) = opts.max_ideas {
        lab.settings.limits.max_ideas = n.max(1);
    }
    match lab.start(mode, &profile, &text.join(" "), None) {
        Ok(_) => {
            finish(&lab, Some(&profile))?;
            Ok(0)
        }
        Err(RunError::Paused { run_id, reason }) => {
            finish(&lab, Some(&profile))?;
            eprintln!("\nRun paused: {reason}\nContinue later with: ideaforge resume {run_id}");
            Ok(EXIT_PAUSED)
        }
        Err(e) => Err(e),
    }
}

fn cmd_resume(home: &Path, run_id: Option<String>, backend: Option<String>) -> Result<u8, RunError> {
    let mut lab = open_lab(home, None, backend)?;
    match lab.resume(run_id.as_deref()) {
        Ok(id) => {
            let run = lab.ledger.get_run(&id)?.ok_or_else(|| RunError::Invalid(format!("no run {id}")))?;
            let profile = load_profile(home, &run.profile).ok();
            finish(&lab, profile.as_ref())?;
            Ok(0)
        }
        Err(RunError::Paused { reason, .. }) => {
            finish(&lab, None)?;
            eprintln!("\nRun paused again: {reason}");
            Ok(EXIT_PAUSED)
        }
        Err(e) => Err(e),
    }
}

fn cmd_status(home: &Path) -> Result<u8, RunError> {
    let ledger = Ledger::open(&home.join("ledger.db"))?;
    let runs = ledger.runs()?;
    if runs.is_empty() {
        println!("No runs yet.");
        return Ok(0);
    }
    println!("Runs (newest first):");
    for r in runs.iter().take(10) {
        let note: String = r.note.chars().take(60).collect();
        println!("  {:<34} {:<8} {:<9} llm={:<3} search={:<3} {note}", r.id, r.status, r.mode, r.llm_calls, r.searches);
    }
    println!("\nIdeas:");
    let mut ideas = ledger.ideas(None)?;
    ideas.sort_by(|a, b| a.verdict.cmp(&b.verdict).then(b.score.unwrap_or(0.0).total_cmp(&a.score.unwrap_or(0.0))));
    for i in ideas {
        let score = i.score.map(fmt_score).unwrap_or_else(|| "-".into());
        println!("  {:<8} {score:>5}  {}", i.verdict, i.data["title"].as_str().unwrap_or(&i.slug));
    }
    Ok(0)
}

fn cmd_report(home: &Path) -> Result<u8, RunError> {
    let ledger = Ledger::open(&home.join("ledger.db"))?;
    let names = list_profiles(home);
    let profile = if names.len() == 1 { load_profile(home, &names[0]).ok() } else { None };
    for (key, path) in write_outputs(&ledger, &home.join("out"), &profile.as_ref().map(profile_line).unwrap_or_default())? {
        println!("{key:<10} {}", path.display());
    }
    Ok(0)
}

fn cmd_sources(home: &Path) -> Result<u8, RunError> {
    let settings = load_settings(home)?;
    println!("Enabled in {}: {}\n", config_path(home).display(), settings.sources.join(", "));
    let mut all = settings.clone();
    all.sources = SOURCES.iter().map(|s| s.to_string()).collect();
    for s in build_sources(&all, home, &HTTP) {
        let mark = if settings.sources.iter().any(|x| x == s.name()) { "on " } else { "off" };
        let state = if s.available() { "ready".to_string() } else { format!("needs setup: {}", s.needs()) };
        println!("  [{mark}] {:<8} {state}", s.name());
    }
    Ok(0)
}

/// Offline demo: made-up profile, pasted evidence and a scripted model.
fn cmd_demo(home: Option<PathBuf>, force: bool) -> Result<u8, RunError> {
    let home = home.unwrap_or_else(|| PathBuf::from(demo::DEFAULT_HOME));
    if home.join("ledger.db").exists() {
        if !force {
            eprintln!("{} already holds a demo. Use --force to rebuild it.", home.display());
            return Ok(2);
        }
        fs::remove_dir_all(&home)?;
    }
    let profile = Profile::from_value(serde_json::from_str(demo::PROFILE_JSON)?)?;
    save_profile(&home, &profile)?;
    let paste = home.join("paste");
    fs::create_dir_all(&paste)?;
    for (name, text) in demo::PASTE_FILES {
        fs::write(paste.join(name), text)?;
    }
    let mut settings = load_settings(&home)?;
    settings.backend = "fake".into();
    settings.sources = vec!["paste".into()];
    settings.backoff_seconds = 0.0;
    save_settings(&home, &settings)?;
    let mut lab = open_lab(&home, Some(demo::script()), None)?;
    lab.start("dig", &profile, &profile.niche.clone(), Some(demo::RUN_ID))?;
    finish(&lab, Some(&profile))?;
    println!("\nThis was a scripted offline demo (fake model, made-up evidence). Open the dashboard in a browser.");
    Ok(0)
}

fn run(cli: Cli) -> Result<u8, RunError> {
    if let Command::Demo { force } = cli.command {
        return cmd_demo(cli.home, force);
    }
    let home = home_dir(cli.home);
    match cli.command {
        Command::Init { profile, from_file, backend, model, sources } => cmd_init(&home, &profile, from_file, backend, model, sources),
        Command::Invent { opts } => cmd_run(&home, "invent", &[], opts),
        Command::Dig { text, opts } => cmd_run(&home, "dig", &text, opts),
        Command::Validate { text, opts } => cmd_run(&home, "validate", &text, opts),
        Command::Resume { run_id, backend } => cmd_resume(&home, run_id, backend),
        Command::Status => cmd_status(&home),
        Command::Report => cmd_report(&home),
        Command::Sources => cmd_sources(&home),
        Command::Demo { .. } => unreachable!(),
    }
}

fn main() -> ExitCode {
    match run(Cli::parse()) {
        Ok(code) => ExitCode::from(code),
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::from(2)
        }
    }
}
