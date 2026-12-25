mod config;
mod daemon;
mod detector;
mod discord;
mod domain;

use std::process::ExitCode;

use clap::{Parser, Subcommand};
use tracing_subscriber::EnvFilter;

use crate::config::Config;
use crate::detector::AgentDetector;
use crate::domain::catalog::AgentCatalog;
use crate::domain::formatter::format_activity;

#[derive(Debug, Parser)]
#[command(
    name = "agent-presence",
    version,
    about = "Cross-platform Discord Rich Presence daemon for AI coding agents"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Detect currently running AI coding agents and preview the Discord activity
    Detect {
        /// Output raw JSON snapshot
        #[arg(long)]
        json: bool,
    },
    /// Run the presence daemon in the foreground
    Run,
    /// Start the presence daemon detached in the background
    Start,
    /// Stop the running background daemon
    Stop,
    /// Show daemon status and configuration summary
    Status {
        /// Output JSON status
        #[arg(long)]
        json: bool,
    },
    /// Toggle privacy mode (masks project names in Discord)
    TogglePrivacy,
    /// Inspect or update configuration
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
    /// Internal Windows named-pipe bridge invoked by WSL over stdin/stdout
    PipeBridge,
}

#[derive(Debug, Subcommand)]
enum ConfigAction {
    /// Print the active config.toml path
    Path,
    /// Print the current configuration
    Show,
    /// Set the Discord Application ID in config.toml
    SetClientId { id: String },
}

fn main() -> ExitCode {
    init_tracing();

    let cli = Cli::parse();
    let result = match cli.command {
        Commands::Detect { json } => cmd_detect(json),
        Commands::Run => daemon::run_foreground().map_err(Into::into),
        Commands::Start => cmd_start(),
        Commands::Stop => cmd_stop(),
        Commands::Status { json } => cmd_status(json),
        Commands::TogglePrivacy => cmd_toggle_privacy(),
        Commands::Config { action } => cmd_config(action),
        Commands::PipeBridge => discord::pipe_bridge::run_pipe_bridge().map_err(Into::into),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

fn init_tracing() {
    let filter = EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("info"));
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_target(false)
        .try_init();
}

fn cmd_detect(json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load()?;
    let catalog = AgentCatalog::load_with_overrides(&Config::agents_file_path())?;
    let mut detector = AgentDetector::new();
    let snapshot = detector.detect(&catalog);

    if json {
        println!("{}", serde_json::to_string_pretty(&snapshot)?);
        return Ok(());
    }

    println!("Agents detected: {}", snapshot.agents.len());
    for (idx, agent) in snapshot.agents.iter().enumerate() {
        let marker = if snapshot.primary_index == Some(idx) {
            "*"
        } else {
            " "
        };
        let project = match (agent.project.as_deref(), agent.branch.as_deref()) {
            (Some(p), Some(b)) => format!("{p} ({b})"),
            (Some(p), None) => p.to_string(),
            _ => "-".to_string(),
        };
        println!(
            " [{marker}] {} (pid {}) - {} | project: {}",
            agent.display_name,
            agent.pid,
            agent.status.label(),
            project
        );
    }

    if let Some(activity) = format_activity(&snapshot, &config, snapshot.timestamp) {
        println!();
        println!("Discord preview:");
        println!("  details: {}", activity.details);
        println!("  state:   {}", activity.state);
        println!(
            "  image:   {} ({})",
            activity.large_image, activity.large_text
        );
    } else {
        println!();
        println!("Discord preview: (cleared - no active agents)");
    }

    Ok(())
}

fn cmd_start() -> Result<(), Box<dyn std::error::Error>> {
    match daemon::start_detached()? {
        Some(pid) => println!("agent-presence started (pid {pid})"),
        None => println!("agent-presence is already running"),
    }
    Ok(())
}

fn cmd_stop() -> Result<(), Box<dyn std::error::Error>> {
    if daemon::stop_daemon()? {
        println!("agent-presence stopped");
    } else {
        println!("agent-presence was not running");
    }
    Ok(())
}

fn cmd_status(json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let info = daemon::status();
    if json {
        println!("{}", serde_json::to_string_pretty(&info)?);
        return Ok(());
    }

    println!("Running:   {}", info.running);
    if let Some(pid) = info.pid {
        println!("PID:       {pid}");
    }
    println!("Config:    {}", info.config_path);
    println!(
        "Client ID: {}",
        if info.client_id_configured {
            "configured"
        } else {
            "not configured"
        }
    );
    println!(
        "Privacy:   {}",
        if info.privacy_mode {
            "enabled"
        } else {
            "disabled"
        }
    );
    Ok(())
}

fn cmd_toggle_privacy() -> Result<(), Box<dyn std::error::Error>> {
    let mut config = Config::load()?;
    config.privacy_mode = !config.privacy_mode;
    config.save()?;
    println!(
        "privacy_mode is now {}",
        if config.privacy_mode {
            "enabled"
        } else {
            "disabled"
        }
    );
    Ok(())
}

fn cmd_config(action: ConfigAction) -> Result<(), Box<dyn std::error::Error>> {
    match action {
        ConfigAction::Path => {
            println!("{}", Config::config_file_path().display());
        }
        ConfigAction::Show => {
            let config = Config::load()?;
            println!("{}", toml::to_string_pretty(&config)?);
        }
        ConfigAction::SetClientId { id } => {
            let trimmed = id.trim();
            if trimmed.is_empty() {
                return Err("client ID cannot be empty".into());
            }
            let mut config = Config::load()?;
            config.client_id = Some(trimmed.to_string());
            config.save()?;
            println!(
                "Saved client_id to {}",
                Config::config_file_path().display()
            );
        }
    }
    Ok(())
}
