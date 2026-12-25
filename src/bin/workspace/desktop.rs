use super::store::{self, State};
use anyhow::{Context, Result, bail, ensure};
use serde_json::{Value, json};
use std::{
    env, fs,
    io::{BufRead, BufReader, Write},
    os::unix::net::UnixStream,
    path::PathBuf,
    process::Command,
    time::Duration,
};

fn runtime(id: &str) -> Result<PathBuf> {
    let root = PathBuf::from(env::var_os("XDG_RUNTIME_DIR").context("no runtime directory")?);
    ensure!(root.is_absolute(), "invalid XDG_RUNTIME_DIR");
    Ok(root.join(format!("baimo-{id}")))
}
fn assets() -> Result<PathBuf> {
    Ok(PathBuf::from(env::var_os("HOME").context("no HOME")?)
        .join(".local/share/baimo-agent/desktop"))
}
fn unit(id: &str) -> String {
    format!("baimo-desktop-{id}.service")
}
fn call(id: &str, socket: &str, cmd: &str) -> Result<Value> {
    let mut stream = UnixStream::connect(runtime(id)?.join("control").join(socket))?;
    stream.set_read_timeout(Some(Duration::from_secs(if cmd == "probe" {
        38
    } else {
        5
    })))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    writeln!(stream, "{cmd}")?;
    let mut response = String::new();
    use std::io::Read;
    BufReader::new(stream)
        .take(32768)
        .read_line(&mut response)?;
    let data: Value = serde_json::from_str(&response)?;
    if let Some(err) = data.get("error") {
        bail!("Files: {err}")
    }
    Ok(data)
}
fn rpc(id: &str, request: Value) -> Result<Value> {
    call(id, "files.sock", &request.to_string())
}
pub fn observe(id: &str) -> Result<Value> {
    let data = rpc(id, json!({"version":1,"action":"observe"}))?;
    ensure!(
        data["version"] == 1 && data["app"] == "cosmic-files",
        "unsupported Files"
    );
    Ok(data)
}
pub fn action(id: &str, action: &str, view: &str, names: &[String]) -> Result<Value> {
    ensure!(matches!(action, "activate" | "select"), "unknown action");
    ensure!(
        rpc(
            id,
            json!({"version":1,"action":action,"view":view,"names":names})
        )?["ok"]
            == true,
        "not acknowledged"
    );
    let after = observe(id)?;
    let target = after["views"]
        .as_array()
        .and_then(|a| a.iter().find(|v| v["view"] == view))
        .context("view gone")?;
    if action == "activate" {
        ensure!(target["active"] == true, "activation not confirmed")
    } else {
        let mut actual: Vec<String> = serde_json::from_value(target["selected"].clone())?;
        let mut expected = names.to_vec();
        actual.sort();
        expected.sort();
        ensure!(actual == expected, "selection not confirmed");
    }
    Ok(after)
}
pub fn sync(id: &str, s: &State) -> Result<()> {
    let root = runtime(id)?.join("work");
    for (name, file) in &s.files {
        ensure!(store::valid(name), "bad path");
        let path = root.join(name);
        if fs::read(&path).is_ok_and(|v| v == file.text.as_bytes()) {
            continue;
        }
        let dir = path.parent().unwrap();
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        tmp.write_all(file.text.as_bytes())?;
        tmp.persist(path)?;
    }
    Ok(())
}
pub fn active(id: &str) -> Result<bool> {
    running(&unit(id))
}
fn running(name: &str) -> Result<bool> {
    Ok(Command::new("systemctl")
        .env_remove("DBUS_SESSION_BUS_ADDRESS")
        .args(["--user", "is-active", "--quiet", name])
        .status()?
        .success())
}
fn start(id: &str, s: &State) -> Result<()> {
    let dir = runtime(id)?;
    let name = unit(id);
    ensure!(!running(&name)?, "desktop already running");
    let a = assets()?;
    ensure!(
        a.join("files").is_file() && a.join("session.py").is_file(),
        "install desktop assets first"
    );
    if dir.exists() {
        fs::remove_dir_all(&dir)?;
    }
    use std::os::unix::fs::DirBuilderExt;
    fs::DirBuilder::new().mode(0o700).create(&dir)?;
    let control = dir.join("control");
    fs::create_dir(&control)?;
    store::materialize(&dir.join("work"), &s.files)?;
    let mut cmd = Command::new("/usr/bin/systemd-run");
    cmd.env_remove("DBUS_SESSION_BUS_ADDRESS").args([
        "--user",
        "--quiet",
        "--collect",
        "--unit",
        &name,
        "-p",
        "MemoryMax=768M",
        "-p",
        "CPUQuota=100%",
        "-p",
        "TasksMax=256",
        "-p",
        "KillMode=control-group",
        "-p",
        "RuntimeMaxSec=8h",
        "-p",
        "UMask=0077",
        "-p",
        "NoNewPrivileges=yes",
        "/usr/bin/env",
        "-i",
        "PATH=/usr/bin",
        "/usr/bin/bwrap",
        "--unshare-all",
        "--die-with-parent",
        "--new-session",
        "--symlink",
        "usr/bin",
        "/bin",
        "--symlink",
        "usr/lib",
        "/lib",
        "--symlink",
        "usr/lib",
        "/lib64",
        "--dev",
        "/dev",
        "--proc",
        "/proc",
        "--tmpfs",
        "/run",
        "--tmpfs",
        "/tmp",
    ]);
    for path in [
        "/usr",
        "/etc/fonts",
        "/etc/passwd",
        "/etc/group",
        "/etc/dbus-1",
    ] {
        cmd.args(["--ro-bind", path, path]);
    }
    cmd.arg("--ro-bind")
        .arg(&a)
        .arg("/opt")
        .arg("--ro-bind")
        .arg(dir.join("work"))
        .arg("/work")
        .arg("--bind")
        .arg(&control)
        .arg("/control")
        .args(["--chdir", "/opt"]);
    for (key, val) in [
        ("PATH", "/opt/usr/bin:/usr/bin"),
        ("LANG", "C.UTF-8"),
        ("LD_LIBRARY_PATH", "/opt/usr/lib"),
        ("WLR_BACKENDS", "headless"),
        ("WLR_HEADLESS_OUTPUTS", "1"),
        ("WLR_RENDERER", "pixman"),
        ("XDG_DATA_DIRS", "/opt/usr/share:/usr/share"),
        ("XKB_CONFIG_ROOT", "/usr/share/X11/xkb"),
    ] {
        cmd.args(["--setenv", key, val]);
    }
    ensure!(
        cmd.args(["/usr/bin/python", "-B", "/opt/session.py"])
            .status()?
            .success(),
        "desktop failed"
    );
    for _ in 0..100 {
        if let Ok(v) = observe(id)
            && v["views"]
                .as_array()
                .is_some_and(|a| !a.is_empty() && a.iter().all(|x| x["ready"] == true))
        {
            println!("{v}");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(150));
    }
    bail!("not ready; inspect journalctl --user -u {name}")
}
pub fn command(id: &str, op: &str) -> Result<()> {
    let d = store::open(id)?;
    let name = unit(id);
    match op {
        "start" => {
            let _g = super::lock(&d)?;
            start(id, &State::load(&d)?)?;
        }
        "observe" => println!("{}", observe(id)?),
        "probe" => {
            let _g = super::lock(&d)?;
            println!("{}", call(id, "display.sock", "probe")?);
        }
        "watch" => {
            let p = env::current_exe()?.with_file_name("baimo-place");
            observe(id)?;
            let status = Command::new("/usr/bin/python")
                .env("GDK_BACKEND", "wayland")
                .env("GSK_RENDERER", "cairo")
                .env("LD_PRELOAD", "libgtk4-layer-shell.so.0")
                .arg(assets()?.join("observe.py"))
                .arg(runtime(id)?.join("control/display.sock"))
                .arg(id)
                .arg(p)
                .arg(d.join("state.json"))
                .status()?;
            ensure!(status.success(), "observer failed")
        }
        "close" => {
            let _g = super::lock(&d)?;
            if running(&name)? {
                ensure!(
                    Command::new("systemctl")
                        .args(["--user", "stop", &name])
                        .status()?
                        .success(),
                    "stop failed"
                );
            }
            let dir = runtime(id)?;
            if dir.exists() {
                fs::remove_dir_all(dir)?;
            }
        }
        _ => bail!("unknown desktop command"),
    };
    Ok(())
}
