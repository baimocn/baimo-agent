#[path = "workspace/desktop.rs"]
mod desktop;
#[path = "workspace/store.rs"]
mod store;
#[path = "workspace/tools.rs"]
mod tools;
use anyhow::{Context, Result, ensure};
use baimo_agent::ipc;
use clap::{Parser, Subcommand};
use std::{
    fs::{self, File},
    io::{self, Read},
    path::{Path, PathBuf},
    time::Duration,
};
use store::State;

#[derive(Parser)]
#[command(version, about = "Bounded Linux project workspaces")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}
#[derive(Subcommand)]
enum Cmd {
    /// Lifecycle and observation of the isolated Wayland desktop.
    Desktop {
        #[arg(value_parser=["start","observe","probe","watch","close"])]
        action: String,
        id: String,
    },
    /// Snapshot selected UTF-8 files from HEAD. Read the goal from stdin.
    Create {
        repo: PathBuf,
        #[arg(long)]
        read: Vec<String>,
        #[arg(long)]
        edit: Vec<String>,
        #[arg(long = "new")]
        outputs: Vec<String>,
    },
    List,
    Status {
        id: String,
    },
    Destination,
    /// Run or resume a task, authorizing this exact model destination.
    Run {
        id: String,
        #[arg(long)]
        target: String,
        #[arg(long)]
        allow_remote: bool,
        /// Grant A1 view operations in this task’s already running desktop.
        #[arg(long)]
        desktop: bool,
        #[arg(long,default_value_t=12,value_parser=clap::value_parser!(u8).range(1..=24))]
        steps: u8,
    },
    /// Request a pause, including cancellation of a pending inference.
    Stop {
        id: String,
    },
    Diff {
        id: String,
    },
    /// Retire a local draft without deleting files or affecting its source.
    Archive {
        id: String,
    },
    Deliver {
        id: String,
    },
}
fn safe(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() || *c == '\n')
        .collect()
}
async fn destination() -> Result<(String, bool)> {
    Ok(ipc::proxy().await?.call("Destination", &()).await?)
}
async fn infer(prompt: &str, target: &str, consent: bool) -> Result<String> {
    let mut answer = ipc::stream(prompt, target, consent).await?;
    let mut raw = String::new();
    while let Some(part) = answer.next().await? {
        raw.push_str(&part);
        ensure!(raw.len() <= 48000, "response limit")
    }
    Ok(raw)
}
async fn stopped(d: &Path) {
    while !d.join("stop").exists() {
        tokio::time::sleep(Duration::from_millis(200)).await
    }
}
fn lock(d: &Path) -> Result<File> {
    let f = File::options()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(d.join("lock"))?;
    f.try_lock().context("workspace busy")?;
    Ok(f)
}
async fn run(id: &str, target: String, remote: bool, steps: u8, desktop: bool) -> Result<()> {
    let d = store::open(id)?;
    let _guard = lock(&d)?;
    let mut s = State::load(&d)?;
    ensure!(s.status != "complete", "already complete");
    ensure!(
        s.target.as_ref().is_none_or(|t| *t == target),
        "destination changed"
    );
    // Only clear a pause left by the previous run, before any model I/O.
    if d.join("stop").exists() {
        fs::remove_file(d.join("stop"))?
    }
    let (actual, cloud) = destination().await?;
    ensure!(
        target == actual && (!cloud || remote),
        "destination mismatch or remote consent missing"
    );
    if desktop {
        desktop::observe(id)?;
        desktop::sync(id, &s)?;
    }
    s.target = Some(target.clone());
    s.status = "running".into();
    s.save(&d)?;
    let result = execute(&mut s, &d, &target, remote, steps, desktop.then_some(id)).await;
    if s.status != "complete" {
        s.status = "paused".into();
        s.save(&d)?;
        println!("paused")
    }
    result
}
async fn execute(
    s: &mut State,
    d: &Path,
    target: &str,
    remote: bool,
    steps: u8,
    desktop: Option<&str>,
) -> Result<()> {
    for turn in 0..steps {
        ensure!(s.history.len() < 48, "total step limit");
        if d.join("stop").exists() {
            break;
        }
        let prompt = tools::prompt(s, desktop)?;
        let answer = tokio::select! {
            _ = stopped(d) => break,
            _ = tokio::signal::ctrl_c() => break,
            res = tokio::time::timeout(Duration::from_secs(190),infer(&prompt,target,remote)) => {
                res.context("gateway timeout")??
            }
        };
        if d.join("stop").exists() {
            break;
        }
        let text = answer.trim();
        let event = match tools::decode(text).and_then(|a| tools::apply(s, a, desktop)) {
            Ok(action) => action,
            Err(e) => {
                s.feedback = format!("Denied: {e}. Choose a valid action.");
                format!("denied: {e}")
            }
        };
        s.history.push(event.clone());
        s.save(d)?;
        if let Some(id) = desktop
            && (event.starts_with("write ") || event.starts_with("replace "))
        {
            desktop::sync(id, s)?;
        }
        println!("{} {}", s.history.len(), safe(&event));
        if turn >= 2
            && event.starts_with("denied:")
            && s.history
                .iter()
                .rev()
                .take_while(|item| item.starts_with("denied:"))
                .count()
                >= 3
        {
            eprintln!("repeated rejection, pausing");
            break;
        }
        if event == "plan" {
            println!("{}", safe(&s.plan))
        }
        if s.status == "complete" {
            println!("{}", safe(&s.summary));
            break;
        }
    }
    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    match Cli::parse().cmd {
        Cmd::Desktop { action, id } => desktop::command(&id, &action)?,
        Cmd::Create {
            repo,
            read,
            edit,
            outputs,
        } => {
            let mut goal = String::new();
            io::stdin().take(2049).read_to_string(&mut goal)?;
            println!("{}", store::create(&repo, goal, read, edit, outputs)?);
        }
        Cmd::List => {
            for entry in fs::read_dir(store::root()?)? {
                let id = entry?.file_name().to_string_lossy().into_owned();
                if let Ok(d) = store::open(&id)
                    && let Ok(s) = State::load(&d)
                {
                    println!("{id} {} {} steps", s.status, s.history.len())
                }
            }
        }
        Cmd::Status { id } => {
            let d = store::open(&id)?;
            let mut s = State::load(&d)?;
            if s.status == "running" && lock(&d).is_ok() {
                s.status = "interrupted".into()
            }
            println!(
                "{}",
                serde_json::to_string_pretty(&serde_json::json!({
                    "id":id, "status":s.status, "revision":s.revision,
                    "goal":s.goal, "target":s.target, "files":s.files.keys().collect::<Vec<_>>(),
                    "writable":s.writable, "plan":s.plan, "actions":s.history,
                    "tested":s.tested, "summary":s.summary,
                }))?
            );
        }
        Cmd::Destination => println!("{}", safe(&destination().await?.0)),
        Cmd::Run {
            id,
            target,
            allow_remote,
            steps,
            desktop,
        } => run(&id, target, allow_remote, steps, desktop).await?,
        Cmd::Stop { id } => {
            let d = store::open(&id)?;
            File::create(d.join("stop"))?;
            println!("pause requested; check status for completion")
        }
        Cmd::Diff { id } => {
            let state = State::load(&store::open(&id)?)?;
            print!("{}", safe(&String::from_utf8(tools::patch(&state)?)?));
        }
        Cmd::Archive { id } => {
            let d = store::open(&id)?;
            let _guard = lock(&d)?;
            ensure!(!desktop::active(&id)?, "close desktop before archive");
            let archive = store::root()?.join("archive");
            fs::create_dir_all(&archive)?;
            ensure!(!archive.join(&id).exists(), "already archived");
            fs::rename(d, archive.join(&id))?;
            println!("archived {id}");
        }
        Cmd::Deliver { id } => {
            let d = store::open(&id)?;
            let _guard = lock(&d)?;
            tools::deliver(&d, &State::load(&d)?)?
        }
    }
    Ok(())
}
