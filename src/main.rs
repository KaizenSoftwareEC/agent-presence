use std::process::ExitCode;

use clap::{Parser, Subcommand};

use agent_presence::config::Config;
use agent_presence::daemon;
use agent_presence::detector::AgentDetector;
use agent_presence::discord;
use agent_presence::domain::catalog::AgentCatalog;
use agent_presence::domain::formatter::format_activity;
use agent_presence::logging;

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
    /// Show daemon liveness, Discord connection state and configuration summary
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
    /// Set the Discord Application ID (17-20 digits) in config.toml
    SetClientId { id: String },
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if !matches!(&cli.command, Commands::Run) {
        logging::init_cli_tracing();
    }
    let result: Result<(), Box<dyn std::error::Error>> = match cli.command {
        Commands::Detect { json } => cmd_detect(json),
        Commands::Run => cmd_run(),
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

fn cmd_run() -> Result<(), Box<dyn std::error::Error>> {
    let _guard = logging::init_daemon_tracing(&logging::default_logs_dir())?;
    Ok(daemon::run_foreground()?)
}

fn cmd_detect(json: bool) -> Result<(), Box<dyn std::error::Error>> {
    let config = Config::load()?;
    let catalog = AgentCatalog::load_with_overrides(&Config::agents_file_path())?;
    let mut detector = AgentDetector::new();
    let snapshot = detector.detect_warm(&catalog, std::time::Duration::from_millis(250));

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
    if let Some(connected) = info.discord_connected {
        println!(
            "Discord:   {}",
            if connected {
                "connected"
            } else {
                "disconnected"
            }
        );
    }
    if let Some(count) = info.agents_count {
        println!("Agents:    {count}");
    }
    if info.unresponsive {
        println!("Health:    unresponsive (stale status snapshot)");
    }
    if let Some(ref err) = info.config_error {
        println!("Config err: {err}");
    }
    if let Some(ref err) = info.last_error {
        if info.config_error.as_deref() != Some(err.as_str()) {
            println!("Last err:  {err}");
        }
    }
    Ok(())
}

fn cmd_toggle_privacy() -> Result<(), Box<dyn std::error::Error>> {
    let current = Config::load()?;
    let config = Config::write_privacy_mode(&Config::config_file_path(), !current.privacy_mode)?;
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
            Config::write_client_id(&Config::config_file_path(), &id)?;
            println!(
                "Saved client_id to {}",
                Config::config_file_path().display()
            );
        }
    }
    Ok(())
}
