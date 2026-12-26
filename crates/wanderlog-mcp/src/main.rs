//! `wanderlog-mcp`: MCP server (stdio) and CLI for editing Wanderlog trips with AI agents.

use std::io::{IsTerminal, Read, Write};

use anyhow::{Context, Result, ensure};
use clap::{Parser, Subcommand};
use serde_json::Value;

use server::{Detail, SearchBatchArgs, TripArgs, WanderlogServer, serve_stdio};
use wanderlog_client::rest::Rest;
use wanderlog_client::session::normalize;

mod auth;
#[cfg(all(test, feature = "live-tests"))]
mod e2e;
mod server;
#[cfg(test)]
mod test_support;
mod timing;

#[derive(Parser)]
#[command(
    name = "wanderlog-mcp",
    version,
    about = "Let AI agents read and edit your Wanderlog trips (MCP server + CLI)"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the MCP server on stdin/stdout (this is what MCP clients launch).
    Serve {
        /// Disable every tool that writes to Wanderlog.
        #[arg(long)]
        read_only: bool,
    },
    /// Check the Wanderlog session or manage its OS credential store entry.
    Auth {
        #[command(subcommand)]
        action: AuthAction,
    },
    /// List your trips.
    Trips,
    /// Print a trip exactly as agents see it.
    Show {
        trip_id: u64,
        /// Include place_id and address for each place.
        #[arg(long)]
        full: bool,
    },
    /// Search for places in one batch, with each name as a separate argument.
    SearchBatch {
        /// Bias all results towards this trip's destination.
        #[arg(long)]
        trip_id: Option<u64>,
        /// 1–5 names or search terms. Quote multi-word queries.
        #[arg(required = true)]
        queries: Vec<String>,
    },
}

#[derive(Subcommand)]
enum AuthAction {
    /// Log in with email and password, then save the verified session to the OS credential store.
    Login,
    /// Read `connect.sid` from stdin, verify it, and save it to the OS credential store.
    Set,
    /// Check whether a working session is configured.
    Status,
    /// Delete the cookie from the OS credential store.
    Clear,
}

#[tokio::main]
async fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Serve { read_only } => serve_stdio(read_only).await,
        Command::Auth {
            action: AuthAction::Login,
        } => auth_login().await,
        Command::Auth {
            action: AuthAction::Set,
        } => auth_set().await,
        Command::Auth {
            action: AuthAction::Status,
        } => auth_status().await,
        Command::Auth {
            action: AuthAction::Clear,
        } => {
            let removed = auth::clear()?;
            println!(
                "{}",
                if removed {
                    "Stored Wanderlog session deleted."
                } else {
                    "No stored session."
                }
            );
            Ok(())
        }
        Command::Trips => {
            let server = WanderlogServer::new(|| auth::load().map(|(cookie, _)| cookie), true);
            // Redacted like MCP output: agents can run this CLI through a shell.
            let text = server.list_trips_impl().await?;
            print!("{}", server.redact(text).await);
            Ok(())
        }
        Command::Show { trip_id, full } => {
            let server = WanderlogServer::new(|| auth::load().map(|(cookie, _)| cookie), true);
            let detail = Some(if full { Detail::Full } else { Detail::Compact });
            let text = server.get_trip_impl(TripArgs { trip_id, detail }).await?;
            print!("{}", server.redact(text).await);
            Ok(())
        }
        Command::SearchBatch { trip_id, queries } => {
            let server = WanderlogServer::new(|| auth::load().map(|(cookie, _)| cookie), true);
            match server
                .search_places_batch_impl(SearchBatchArgs { queries, trip_id })
                .await
            {
                Ok(text) => println!("{}", server.redact(text).await),
                Err(error) => anyhow::bail!("{}", server.redact(format!("{error:#}")).await),
            }
            Ok(())
        }
    }
}

async fn auth_login() -> Result<()> {
    let store = auth::require_persistent_store()?;
    ensure!(
        std::io::stdin().is_terminal(),
        "run `wanderlog-mcp auth login` in an interactive terminal; password input is hidden"
    );
    eprint!("Wanderlog email: ");
    std::io::stderr().flush()?;
    let mut email = String::new();
    std::io::stdin().read_line(&mut email)?;
    ensure!(!email.trim().is_empty(), "Wanderlog email cannot be empty");
    let (cookie, user) = {
        let password = rpassword::prompt_password("Wanderlog password (hidden): ")
            .context("cannot read a hidden password from this terminal")?;
        Rest::login(&email, &password).await?
    };
    auth::save(store, &cookie)?;
    println!(
        "Saved to the OS credential store. Logged in as {}.",
        username(&user)
    );
    Ok(())
}

async fn auth_set() -> Result<()> {
    let store = auth::require_persistent_store()?;
    let interactive = std::io::stdin().is_terminal();
    let raw = if interactive {
        #[cfg(target_os = "macos")]
        eprintln!("Tip: `pbpaste | wanderlog-mcp auth set` also works.");
        // rpassword reads from the TTY with echo off and errors out if it cannot hide the input,
        // so the cookie is never shown on screen.
        rpassword::prompt_password(
            "Paste the value of the wanderlog.com `connect.sid` cookie (hidden): ",
        )
        .context(
            "cannot read a hidden value from this terminal; pass the cookie through stdin instead",
        )?
    } else {
        let mut buf = String::new();
        std::io::stdin().read_to_string(&mut buf)?;
        buf
    };
    let cookie = normalize(&raw)?;
    let user = Rest::new(&cookie)?
        .current_user()
        .await?
        .context("Wanderlog does not accept this cookie as a logged-in session (wrong value, or logged out?)")?;
    auth::save(store, &cookie)?;
    println!(
        "Saved to the OS credential store. Logged in as {}.",
        username(&user)
    );
    #[cfg(target_os = "macos")]
    println!("The cookie is probably still on your clipboard: clear it with `pbcopy < /dev/null`.");
    Ok(())
}

async fn auth_status() -> Result<()> {
    let (cookie, source) = match auth::load() {
        Ok(found) => found,
        Err(e) => {
            println!("Not configured: {e:#}");
            return Ok(());
        }
    };
    let from = match source {
        auth::Source::Env => format!("the {} environment variable", auth::ENV_VAR),
        auth::Source::Stored => "the OS credential store".to_owned(),
    };
    match Rest::new(&cookie)?.current_user().await? {
        Some(user) => println!(
            "OK: logged in as {} (session from {from}).",
            username(&user)
        ),
        None => println!(
            "The session from {from} is no longer logged in; {}.",
            auth::setup_hint()
        ),
    }
    Ok(())
}

fn username(user: &Value) -> String {
    let field = |k: &str| {
        user.get(k)
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
    };
    field("username")
        .or_else(|| field("name"))
        .unwrap_or("(unknown)")
        .to_owned()
}

#[cfg(test)]
#[path = "tests/main.rs"]
mod tests;
