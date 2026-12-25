use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    env,
    fs::{self, File},
    io::Write,
    os::unix::fs::{DirBuilderExt, MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    process::Command,
};
use tempfile::NamedTempFile;

pub const MAX_FILE: usize = 16 * 1024;
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Entry {
    pub text: String,
    pub executable: bool,
}
pub type Tree = BTreeMap<String, Entry>;
#[derive(Serialize, Deserialize)]
pub struct State {
    pub revision: String,
    pub goal: String,
    pub base: Tree,
    pub files: Tree,
    pub writable: Vec<String>,
    pub status: String,
    pub target: Option<String>,
    pub plan: String,
    pub history: Vec<String>,
    pub feedback: String,
    #[serde(default)]
    pub test_log: String,
    pub tested: bool,
    pub summary: String,
}
pub fn root() -> Result<PathBuf> {
    let path = if let Some(p) = env::var_os("XDG_STATE_HOME") {
        PathBuf::from(p)
    } else {
        PathBuf::from(env::var_os("HOME").context("HOME")?).join(".local/state")
    }
    .join("baimo-agent/workspaces");
    ensure!(path.is_absolute(), "absolute state directory required");
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&path)?;
    private(&path)?;
    Ok(path)
}
fn private(p: &Path) -> Result<()> {
    let md = p.symlink_metadata()?;
    ensure!(
        md.is_dir() && md.mode() & 0o077 == 0,
        "expected private directory"
    );
    Ok(())
}
pub fn open(id: &str) -> Result<PathBuf> {
    ensure!(
        id.starts_with("ws-") && id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-'),
        "invalid ID"
    );
    let p = root()?.join(id);
    private(&p)?;
    Ok(p)
}
pub fn valid(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 200
        && name.split('/').all(|s| {
            !s.is_empty()
                && !s.starts_with('.')
                && !s.starts_with('-')
                && s.chars().all(|c| c.is_alphanumeric() || "._- ".contains(c))
        })
}
fn git(repo: &Path, args: &[&str]) -> Result<Vec<u8>> {
    let r = Command::new("/usr/bin/git")
        .arg("--literal-pathspecs")
        .arg("-C")
        .arg(repo)
        .args(args)
        .env_clear()
        .env("PATH", "/usr/bin")
        .output()?;
    ensure!(r.status.success(), "Git failed: {}", args[0]);
    Ok(r.stdout)
}
pub fn create(
    repo: &Path,
    goal: String,
    read: Vec<String>,
    edit: Vec<String>,
    new: Vec<String>,
) -> Result<String> {
    ensure!(
        !goal.trim().is_empty() && goal.len() <= 2048,
        "task must be 1-2048 bytes"
    );
    let revision = String::from_utf8(git(repo, &["rev-parse", "--verify", "HEAD^{commit}"])?)?
        .trim()
        .to_owned();
    let mut entries = Tree::new();
    let mut paths: Vec<&String> = read.iter().chain(&edit).chain(&new).collect();
    ensure!(!read.is_empty() || !edit.is_empty(), "empty snapshot");
    ensure!(
        paths.len() <= 32 && edit.len() + new.len() > 0,
        "select at most 32 paths and one or more outputs"
    );
    paths.sort();
    for (i, n) in paths.iter().enumerate() {
        ensure!(
            valid(n)
                && paths[..i]
                    .iter()
                    .all(|p| p != n && !n.starts_with(&format!("{p}/"))),
            "invalid or overlapping path {n}"
        );
        let raw = git(repo, &["ls-tree", "-z", &revision, "--", n])?;
        if new.contains(n) {
            ensure!(raw.is_empty(), "file exists: {n}");
            let mut parent = Path::new(n).parent();
            while let Some(p) = parent.filter(|p| !p.as_os_str().is_empty()) {
                let m = git(
                    repo,
                    &["ls-tree", "-z", &revision, "--", p.to_str().unwrap()],
                )?;
                ensure!(
                    m.is_empty() || m.starts_with(b"040000 tree "),
                    "invalid parent"
                );
                parent = p.parent();
            }
            continue;
        }
        let meta = String::from_utf8(raw)?;
        let Some((info, path)) = meta.trim_end_matches('\0').split_once('\t') else {
            bail!("missing file {n}")
        };
        ensure!(
            path == n.as_str()
                && (info.starts_with("100644 blob ") || info.starts_with("100755 blob ")),
            "only regular tracked files"
        );
        let oid = info.split_whitespace().last().unwrap();
        let size = String::from_utf8(git(repo, &["cat-file", "-s", oid])?)?
            .trim()
            .parse::<usize>()?;
        ensure!(size <= MAX_FILE, "file too large");
        let text = String::from_utf8(git(repo, &["cat-file", "blob", oid])?)?;
        ensure!(!text.contains('\0'), "binary data");
        entries.insert(
            n.to_string(),
            Entry {
                text,
                executable: info.starts_with("100755"),
            },
        );
    }
    let tmp = tempfile::Builder::new().prefix("ws-").tempdir_in(root()?)?;
    fs::set_permissions(tmp.path(), fs::Permissions::from_mode(0o700))?;
    let state = State {
        revision,
        goal,
        base: entries.clone(),
        files: entries,
        writable: edit.into_iter().chain(new).collect(),
        status: "ready".into(),
        target: None,
        plan: String::new(),
        history: vec![],
        feedback: String::new(),
        test_log: String::new(),
        tested: false,
        summary: String::new(),
    };
    state.save(tmp.path())?;
    Ok(tmp
        .keep()
        .file_name()
        .unwrap()
        .to_string_lossy()
        .into_owned())
}
impl State {
    pub fn load(d: &Path) -> Result<Self> {
        Ok(serde_json::from_reader(File::open(d.join("state.json"))?)?)
    }
    pub fn save(&self, d: &Path) -> Result<()> {
        let mut tmp = NamedTempFile::new_in(d)?;
        serde_json::to_writer(&mut tmp, self)?;
        tmp.as_file().sync_all()?;
        tmp.persist(d.join("state.json"))?;
        File::open(d)?.sync_all()?;
        Ok(())
    }
    pub fn put(&mut self, path: String, text: String) -> Result<()> {
        ensure!(
            self.writable.contains(&path) && valid(&path),
            "path outside grant"
        );
        ensure!(
            text.len() <= MAX_FILE && !text.contains('\0'),
            "invalid content"
        );
        let executable = self.files.get(&path).is_some_and(|e| e.executable);
        self.files.insert(path, Entry { text, executable });
        self.test_log.clear();
        self.tested = false;
        Ok(())
    }
}
pub fn materialize(p: &Path, tree: &Tree) -> Result<()> {
    fs::create_dir(p)?;
    for (name, entry) in tree {
        ensure!(valid(name), "bad path");
        let path = p.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        let mut f = File::create_new(path)?;
        f.write_all(entry.text.as_bytes())?;
        f.set_permissions(fs::Permissions::from_mode(if entry.executable {
            0o755
        } else {
            0o644
        }))?;
    }
    Ok(())
}
