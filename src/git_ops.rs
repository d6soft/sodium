use std::collections::{BTreeSet, HashSet};
use std::path::Path;
use std::process::Command;

pub fn git_fetch(path: &Path) -> Result<String, String> {
    let output = Command::new("git")
        .args(["fetch", "--prune", "origin"])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if output.status.success() {
        return Ok("Fetch complete — remote intel updated".into());
    }
    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
    // git fetch writes to stderr even on success
    if output.status.code() == Some(0) || err.contains("From") {
        Ok("Fetch complete".into())
    } else {
        Err(err)
    }
}

pub fn git_pull(path: &Path, branch: &str, rebase: bool) -> Result<String, String> {
    let mut args = vec!["pull"];
    if rebase {
        args.push("--rebase");
    }
    args.push("origin");
    args.push(branch);

    let output = Command::new("git")
        .args(&args)
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if output.status.success() {
        let mode = if rebase { "rebase" } else { "merge" };
        return Ok(format!("Pull complete ({}) — branch synced", mode));
    }
    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if err.contains("Already up to date") {
        Ok("Already up to date".into())
    } else {
        Err(err)
    }
}

/// Force-push `branch` to the named mirror remote. Origin is the source of
/// truth, mirrors are aligned via --force. Adds the remote on first call if
/// missing. Returns Ok(()) on success, Err(stderr) on failure.
pub fn mirror_push(path: &Path, branch: &str, remote_name: &str, url: &str) -> Result<(), String> {
    let check = Command::new("git")
        .args(["remote", "get-url", remote_name])
        .current_dir(path)
        .output();
    let has_remote = check.as_ref().map(|o| o.status.success()).unwrap_or(false);
    if !has_remote {
        let add = Command::new("git")
            .args(["remote", "add", remote_name, url])
            .current_dir(path)
            .output()
            .map_err(|e| format!("remote add: {}", e))?;
        if !add.status.success() {
            return Err(String::from_utf8_lossy(&add.stderr).trim().to_string());
        }
    }

    let push = Command::new("git")
        .args(["push", "--force", remote_name, branch])
        .current_dir(path)
        .output()
        .map_err(|e| format!("push: {}", e))?;

    if push.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&push.stderr).trim().to_string())
    }
}

pub fn git_push_main(path: &Path) -> Result<(String, usize), String> {
    // origin/main avant le push : borne basse des commits expédiés (TT3432).
    let before = rev_parse(path, "origin/main");
    let output = Command::new("git")
        .args(["push", "origin", "main"])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if output.status.success() {
        emit_ship_milestones(path, before.as_deref());
        let cleaned = cleanup_merged_branches(path);
        return Ok(("Push complete — intel transmitted".into(), cleaned));
    }
    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if err.contains("Everything up-to-date") {
        Ok(("Already synced — nothing to transmit".into(), 0))
    } else {
        Err(err)
    }
}

pub fn git_backup(path: &Path, branch: &str) -> Result<String, String> {
    if branch == "main" {
        return Err("Use Push for main branch".into());
    }
    let output = Command::new("git")
        .args(["push", "origin", branch])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if output.status.success() {
        return Ok(format!("{} backed up to origin", branch));
    }
    let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if err.contains("Everything up-to-date") {
        Ok("Already backed up".into())
    } else {
        Err(err)
    }
}

pub fn git_new_branch(path: &Path, name: &str) -> Result<String, String> {
    if name.is_empty() {
        return Err("Empty branch name".into());
    }
    let output = Command::new("git")
        .args(["checkout", "-b", name])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if output.status.success() {
        Ok(format!("Branch '{}' created & active", name))
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(err)
    }
}

/// Merge a feature branch into main. Stashes any local changes, checks out
/// main if not already on it, runs `git merge <feature>`, then pops the stash.
/// Leaves the repo on main on success or failure.
pub fn git_merge_into_main(path: &Path, feature: &str) -> Result<String, String> {
    if feature.is_empty() {
        return Err("Empty feature branch name".into());
    }
    if feature == "main" {
        return Err("Cannot merge main into itself".into());
    }

    let head = Command::new("git")
        .args(["rev-parse", "--abbrev-ref", "HEAD"])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;
    let current = String::from_utf8_lossy(&head.stdout).trim().to_string();
    let on_main = current == "main";

    let mut did_stash = false;
    if !on_main {
        if let Ok(stash_out) = Command::new("git")
            .args(["stash", "push", "-m", "sodium-auto-merge"])
            .current_dir(path)
            .output()
        {
            let msg = String::from_utf8_lossy(&stash_out.stdout);
            did_stash = !msg.contains("No local changes");
        }

        let checkout = Command::new("git")
            .args(["checkout", "main"])
            .current_dir(path)
            .output()
            .map_err(|e| format!("{}", e))?;
        if !checkout.status.success() {
            let err = String::from_utf8_lossy(&checkout.stderr).trim().to_string();
            if did_stash {
                let _ = Command::new("git")
                    .args(["stash", "pop"])
                    .current_dir(path)
                    .output();
            }
            return Err(format!("checkout main: {}", err));
        }
    }

    let merge = Command::new("git")
        .args(["merge", feature])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if did_stash {
        let _ = Command::new("git")
            .args(["stash", "pop"])
            .current_dir(path)
            .output();
    }

    if merge.status.success() {
        Ok(format!("'{}' merged into main", feature))
    } else {
        let err = String::from_utf8_lossy(&merge.stderr).trim().to_string();
        Err(err)
    }
}

pub fn git_switch_branch(path: &Path, branch: &str) -> Result<String, String> {
    let output = Command::new("git")
        .args(["checkout", branch])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if output.status.success() {
        Ok(format!("Switched to '{}'", branch))
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(err)
    }
}

pub fn git_commit(path: &Path, message: &str, files: &[String]) -> Result<String, String> {
    if message.is_empty() {
        return Err("Empty commit message".into());
    }

    // TT3593 : rattraper origin/main avant de commiter (postes synchronisés
    // par Syncthing sans .git), pour ne jamais recommiter un travail distant.
    let synced = git_sync_origin(path)?;

    // TT705: Auto-clean tracked files matching .gitignore before staging
    let cleaned = git_clean_tracked_ignored(path);

    // Stage files (jamais les copies de conflit Syncthing)
    if files.is_empty() {
        Command::new("git")
            .args(["add", "-A", "--", ".", SYNC_CONFLICT_EXCLUDE])
            .current_dir(path)
            .output()
            .map_err(|e| format!("{}", e))?;
    } else {
        let mut args: Vec<&str> = vec!["add", "--"];
        for f in files.iter().filter(|f| !f.contains(".sync-conflict-")) {
            args.push(f.as_str());
        }
        Command::new("git")
            .args(&args)
            .current_dir(path)
            .output()
            .map_err(|e| format!("{}", e))?;
    }

    let nfd = drop_nfd_twins(path)?;

    if git(path, &["diff", "--cached", "--quiet"]).is_ok() {
        return Err(format!("Rien à commiter : {}", synced));
    }

    let output = Command::new("git")
        .args(["commit", "-m", message])
        .current_dir(path)
        .output()
        .map_err(|e| format!("{}", e))?;

    if output.status.success() {
        let mut suffix = String::new();
        if cleaned > 0 {
            suffix.push_str(&format!(" ({} cached files cleaned)", cleaned));
        }
        if nfd > 0 {
            suffix.push_str(&format!(" ({} doublons NFD retirés)", nfd));
        }
        Ok(format!("Commit recorded: {}{} — {}", message, suffix, synced))
    } else {
        let err = String::from_utf8_lossy(&output.stderr).trim().to_string();
        Err(err)
    }
}

/// Detect known build/artifact directories present locally and not covered
/// by the root .gitignore (regardless of git tracking). Scans root + nested
/// subprojects. Returns directory prefixes (e.g., "joris/target/").
pub fn detect_suspect_unignored(path: &Path) -> Vec<String> {
    const SUSPECT: &[&str] = &[
        "target", "node_modules", ".next", "dist",
        ".svelte-kit", "__pycache__", ".dart_tool",
    ];

    let ignored = read_gitignore_patterns(path);
    let mut found = BTreeSet::new();

    for dir in SUSPECT {
        if path.join(dir).is_dir() {
            let entry = format!("{}/", dir);
            if !ignored.contains(&entry) {
                found.insert(entry);
            }
        }
    }

    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let ep = entry.path();
            if !ep.is_dir() { continue; }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') { continue; }

            let mut sub_suspects: Vec<&str> = Vec::new();
            if ep.join("Cargo.toml").exists() { sub_suspects.push("target"); }
            if ep.join("package.json").exists() {
                sub_suspects.extend_from_slice(&["node_modules", ".next", ".svelte-kit", "dist"]);
            }
            if ep.join("go.mod").exists() { sub_suspects.push("vendor"); }
            if ep.join("pubspec.yaml").exists() { sub_suspects.extend_from_slice(&[".dart_tool", "build"]); }

            for dir in sub_suspects {
                let nested = format!("{}/{}", name, dir);
                if ep.join(dir).is_dir() {
                    let pattern = format!("{}/", nested);
                    if !ignored.contains(&pattern) {
                        found.insert(pattern);
                    }
                }
            }
        }
    }

    found.into_iter().collect()
}

/// Detect sensitive files (env, ssh keys, certs) present in the working tree
/// and not covered by .gitignore. Uses `git ls-files --others --cached
/// --exclude-standard` so .gitignore-covered paths are filtered out by git.
/// Returns repo-relative file paths.
pub fn detect_unignored_sensitive(path: &Path) -> Vec<String> {
    let listing = Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .current_dir(path)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let mut found = BTreeSet::new();
    for line in listing.lines() {
        let p = line.trim();
        if p.is_empty() { continue; }
        let basename = match Path::new(p).file_name().and_then(|n| n.to_str()) {
            Some(s) => s,
            None => continue,
        };
        if is_sensitive_basename(basename) {
            found.insert(p.to_string());
        }
    }
    found.into_iter().collect()
}

/// Detect large data dumps (`.sql`, `.csv` > 100 KiB) present and not ignored.
/// Returns (relative path, size in bytes) tuples.
pub fn detect_unignored_large_data(path: &Path) -> Vec<(String, u64)> {
    const THRESHOLD: u64 = 100 * 1024;
    let listing = Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .current_dir(path)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let mut found: Vec<(String, u64)> = Vec::new();
    for line in listing.lines() {
        let p = line.trim();
        if p.is_empty() { continue; }
        let basename = match Path::new(p).file_name().and_then(|n| n.to_str()) {
            Some(s) => s,
            None => continue,
        };
        let ext = basename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if !matches!(ext.as_str(), "sql" | "csv") { continue; }
        if let Ok(meta) = std::fs::metadata(path.join(p)) {
            if meta.len() > THRESHOLD {
                found.push((p.to_string(), meta.len()));
            }
        }
    }
    found.sort();
    found
}

/// Detect archive files (`.zip`, `.rar`, `.7z`, `.tar`, `.tgz`, `.tbz2`,
/// `.txz`, `.tzst`, `.iso`, `.dmg`) present and not ignored.
/// Returns (relative path, size in bytes) tuples.
pub fn detect_unignored_archives(path: &Path) -> Vec<(String, u64)> {
    const ARCHIVE_EXTS: &[&str] = &[
        "zip", "rar", "7z", "tar", "tgz", "tbz2", "txz", "tzst", "iso", "dmg",
    ];
    let listing = Command::new("git")
        .args(["ls-files", "--cached", "--others", "--exclude-standard"])
        .current_dir(path)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();

    let mut found: Vec<(String, u64)> = Vec::new();
    for line in listing.lines() {
        let p = line.trim();
        if p.is_empty() { continue; }
        let basename = match Path::new(p).file_name().and_then(|n| n.to_str()) {
            Some(s) => s,
            None => continue,
        };
        let ext = basename.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
        if !ARCHIVE_EXTS.contains(&ext.as_str()) { continue; }
        if let Ok(meta) = std::fs::metadata(path.join(p)) {
            found.push((p.to_string(), meta.len()));
        }
    }
    found.sort();
    found
}

fn is_sensitive_basename(name: &str) -> bool {
    if name == ".env" { return true; }
    if name.starts_with(".env.") {
        // Skip canonical "template" variants meant to be committed.
        const SAFE_SUFFIX: &[&str] = &[".example", ".sample", ".template", ".dist"];
        if !SAFE_SUFFIX.iter().any(|s| name.ends_with(s)) {
            return true;
        }
    }
    if matches!(name, "id_rsa" | "id_dsa" | "id_ed25519" | "id_ecdsa") {
        return true;
    }
    if let Some(ext) = name.rsplit('.').next() {
        if matches!(ext.to_ascii_lowercase().as_str(), "pem" | "p12" | "pfx") {
            return true;
        }
    }
    false
}

/// Read the root .gitignore patterns into a set of trimmed non-empty,
/// non-comment lines. Returns empty set if file is absent.
fn read_gitignore_patterns(path: &Path) -> HashSet<String> {
    let mut set = HashSet::new();
    if let Ok(content) = std::fs::read_to_string(path.join(".gitignore")) {
        for line in content.lines() {
            let l = line.trim();
            if l.is_empty() || l.starts_with('#') { continue; }
            set.insert(l.to_string());
        }
    }
    set
}

/// List nested .gitignore files (one level deep, excluding root).
/// Returns relative paths like "subproject/.gitignore".
pub fn find_nested_gitignores(path: &Path) -> Vec<String> {
    let mut out = Vec::new();
    if let Ok(entries) = std::fs::read_dir(path) {
        for entry in entries.flatten() {
            let ep = entry.path();
            if !ep.is_dir() { continue; }
            let name = entry.file_name().to_string_lossy().to_string();
            if name.starts_with('.') { continue; }
            if ep.join(".gitignore").is_file() {
                out.push(format!("{}/.gitignore", name));
            }
        }
    }
    out.sort();
    out
}

/// Append entries to the root .gitignore under a "Sodium auto-added" section.
/// Skips entries already present. Returns number actually added.
pub fn append_to_root_gitignore(path: &Path, entries: &[String]) -> usize {
    let gi_path = path.join(".gitignore");
    let existing = std::fs::read_to_string(&gi_path).unwrap_or_default();
    let existing_set = read_gitignore_patterns(path);

    let mut seen: HashSet<String> = existing_set.clone();
    let mut to_add: Vec<&String> = Vec::new();
    for e in entries {
        if seen.insert(e.clone()) {
            to_add.push(e);
        }
    }
    if to_add.is_empty() { return 0; }

    let header = "# ── Sodium auto-added ──";
    let mut new_content = existing.clone();
    if !new_content.is_empty() && !new_content.ends_with('\n') {
        new_content.push('\n');
    }
    if !new_content.contains(header) {
        if !new_content.is_empty() {
            new_content.push('\n');
        }
        new_content.push_str(header);
        new_content.push('\n');
    }
    for e in &to_add {
        new_content.push_str(e);
        new_content.push('\n');
    }
    let _ = std::fs::write(&gi_path, new_content);
    to_add.len()
}

/// Merge a nested .gitignore into the root one (prefixed with subdir path)
/// and delete the source file. Returns number of patterns merged.
pub fn merge_nested_gitignore(path: &Path, nested_relpath: &str) -> Result<usize, String> {
    let nested_full = path.join(nested_relpath);
    let content = std::fs::read_to_string(&nested_full)
        .map_err(|e| format!("read {}: {}", nested_relpath, e))?;

    let prefix = nested_relpath
        .strip_suffix("/.gitignore")
        .ok_or_else(|| "invalid nested gitignore path".to_string())?;

    let mut prefixed: Vec<String> = Vec::new();
    for line in content.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') { continue; }
        let (neg, pat) = if let Some(rest) = l.strip_prefix('!') {
            ("!", rest)
        } else {
            ("", l)
        };
        let anchored = pat.strip_prefix('/').unwrap_or(pat);
        prefixed.push(format!("{}{}/{}", neg, prefix, anchored));
    }

    let count = prefixed.len();
    append_to_root_gitignore(path, &prefixed);
    std::fs::remove_file(&nested_full)
        .map_err(|e| format!("remove {}: {}", nested_relpath, e))?;
    Ok(count)
}

/// List tracked files that match current .gitignore patterns.
pub fn git_tracked_ignored(path: &Path) -> Vec<String> {
    Command::new("git")
        .args(["ls-files", "--cached", "-i", "--exclude-standard"])
        .current_dir(path)
        .output()
        .ok()
        .filter(|o| o.status.success())
        .map(|o| {
            String::from_utf8_lossy(&o.stdout)
                .lines()
                .map(String::from)
                .collect()
        })
        .unwrap_or_default()
}

/// Remove a single file from the git index (git rm --cached) without
/// touching the working tree. Returns true if the rm command succeeded
/// (which includes the case where the file was not tracked).
pub fn git_rm_cached_one(path: &Path, file: &str) -> bool {
    Command::new("git")
        .args(["rm", "--cached", "--quiet", "--ignore-unmatch", "--", file])
        .current_dir(path)
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

/// Remove tracked files that match .gitignore from the index (git rm --cached).
/// Returns count of files cleaned.
pub fn git_clean_tracked_ignored(path: &Path) -> usize {
    let files = git_tracked_ignored(path);
    if files.is_empty() {
        return 0;
    }
    let count = files.len();
    let mut args: Vec<&str> = vec!["rm", "--cached", "--quiet", "--"];
    for f in &files {
        args.push(f.as_str());
    }
    let _ = Command::new("git")
        .args(&args)
        .current_dir(path)
        .output();
    count
}

fn cleanup_merged_branches(path: &Path) -> usize {
    let output = Command::new("git")
        .args(["branch", "--merged", "main", "--format=%(refname:short)"])
        .current_dir(path)
        .output();

    let mut cleaned = 0;
    if let Ok(o) = output {
        let branches = String::from_utf8_lossy(&o.stdout);
        for branch in branches.lines() {
            let branch = branch.trim();
            if branch.is_empty() || branch == "main" {
                continue;
            }
            let _ = Command::new("git")
                .args(["branch", "-d", branch])
                .current_dir(path)
                .output();
            let _ = Command::new("git")
                .args(["push", "origin", "--delete", branch])
                .current_dir(path)
                .output();
            cleaned += 1;
        }
    }
    cleaned
}

fn rev_parse(path: &Path, rev: &str) -> Option<String> {
    let out = Command::new("git").args(["rev-parse", rev]).current_dir(path).output().ok()?;
    out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_string())
}

/// Jalon `ship` de la timeline /pilotage de Lortask (TT3432) : chaque task
/// citée (`TT1234`) par un commit qui vient de partir sur origin/main est
/// jalonnée via la CLI `titan`. Best effort et silencieux : sans `titan`, ou
/// sur un projet hors Titan, le push n'en est pas affecté.
fn emit_ship_milestones(path: &Path, before: Option<&str>) {
    let Some(before) = before else { return };
    let Ok(out) = Command::new("git")
        .args(["log", "--format=%s", &format!("{before}..main")])
        .current_dir(path)
        .output()
    else {
        return;
    };
    let head = rev_parse(path, "main").unwrap_or_default();
    let commit: String = head.chars().take(12).collect();
    let tts: BTreeSet<String> = String::from_utf8_lossy(&out.stdout)
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| w.len() > 2 && w.starts_with("TT") && w[2..].chars().all(|c| c.is_ascii_digit()))
        .map(str::to_string)
        .collect();
    for tt in tts {
        let _ = Command::new("titan")
            .args(["task", "milestone", &tt, "ship", "--commit", &commit])
            .current_dir(path)
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
    }
}

// ── TT3593 : rattrapage d'origin et doublons NFD ─────────────────────────

/// Pathspec qui écarte les copies de conflit Syncthing de `git add`.
const SYNC_CONFLICT_EXCLUDE: &str = ":(exclude,glob)**/*.sync-conflict-*";

/// Fichiers régénérés localement (Titan) : en cas d'écart, la version
/// distante fait foi.
const GENERATED: &[&str] = &["ROADMAP.md"];

/// Lance `git <args>` ; Ok(stdout) si le code retour vaut 0, Err(stderr) sinon.
fn git(path: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git")
        .args(args)
        .current_dir(path)
        .output()
        .map_err(|e| format!("git {}: {}", args.join(" "), e))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).to_string())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        let out = String::from_utf8_lossy(&out.stdout).trim().to_string();
        Err(if err.is_empty() { out } else { err })
    }
}

fn split_z(s: &str) -> impl Iterator<Item = &str> {
    s.split('\0').filter(|p| !p.is_empty())
}

fn nfc(p: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    p.nfc().collect()
}

/// Blob d'un chemin dans un commit (`rev:path`), None s'il n'y existe pas.
fn blob_at(path: &Path, rev: &str, file: &str) -> Option<String> {
    git(path, &["rev-parse", "--verify", "--quiet", &format!("{rev}:{file}")])
        .ok()
        .map(|s| s.trim().to_string())
}

/// Un écart entre HEAD et origin/main est bénin s'il porte sur un fichier
/// généré, ou sur un nom NFD dont le jumeau NFC a le même contenu.
fn benign_diff(path: &Path, file: &str) -> bool {
    if GENERATED.contains(&file) {
        return true;
    }
    let twin = nfc(file);
    if twin == file {
        return false;
    }
    ["HEAD", "origin/main"].iter().all(|rev| match blob_at(path, rev, file) {
        None => true,
        Some(b) => blob_at(path, rev, &twin).as_deref() == Some(b.as_str()),
    })
}

/// Rattrape origin/main avant un commit (TT3593). Les postes synchronisés
/// par Syncthing sans `.git` reçoivent les fichiers d'un commit distant
/// sous forme de modifications locales : on les recale sur origin/main au
/// lieu de les recommiter.
///
/// - origin injoignable ou sans main : rien à faire, non bloquant ;
/// - HEAD contient déjà origin/main : à jour ;
/// - commits locaux qui ne diffèrent d'origin/main que par des écarts
///   bénins (doublon) : la branche est alignée sur origin/main ;
/// - sinon : `rebase --autostash origin/main`, annulé en cas de conflit.
pub fn git_sync_origin(path: &Path) -> Result<String, String> {
    // Sous macOS, les noms de fichiers doivent entrer dans git en NFC, dès
    // le rattrapage (TT3599) et pas seulement au commit.
    #[cfg(target_os = "macos")]
    let _ = git(path, &["config", "core.precomposeunicode", "true"]);
    let before = vanished(path);
    let twins = nfd_twins(path).unwrap_or_default();
    let msg = sync_inner(path)?;
    // Un commit venu d'ailleurs qui retire des jumeaux NFD les efface du
    // disque : on les remet (copie du NFC) et on les exclut localement,
    // pour que Syncthing ne propage aucune suppression vers macOS.
    let untracked: Vec<(String, String)> = twins
        .into_iter()
        .filter(|(f, _)| blob_at(path, "HEAD", f).is_none())
        .collect();
    restore_nfd_on_disk(path, &untracked);
    for (f, _) in &untracked {
        exclude_locally(path, f)?;
    }
    // Sous macOS, supprimer un chemin NFD (commit de nettoyage venu d'un
    // autre poste) efface aussi son jumeau NFC, qui est le même fichier
    // pour APFS. On restaure tout fichier suivi que le rattrapage a fait
    // disparaître du disque.
    let lost: Vec<String> = vanished(path).into_iter().filter(|f| !before.contains(f)).collect();
    for f in &lost {
        git_raw(path, &["checkout", "HEAD", "--", f])?;
    }
    Ok(if lost.is_empty() { msg } else { format!("{msg}, {} fichier(s) restauré(s)", lost.len()) })
}

/// Fichiers suivis absents du disque.
fn vanished(path: &Path) -> HashSet<String> {
    git(path, &["ls-files", "--deleted", "-z"])
        .map(|s| split_z(&s).map(String::from).collect())
        .unwrap_or_default()
}

fn sync_inner(path: &Path) -> Result<String, String> {
    if git_fetch(path).is_err() {
        return Ok("origin injoignable, rattrapage sauté".into());
    }
    if git(path, &["rev-parse", "--verify", "--quiet", "origin/main"]).is_err() {
        return Ok("pas de origin/main".into());
    }
    if git(path, &["merge-base", "--is-ancestor", "origin/main", "HEAD"]).is_ok() {
        return Ok("à jour avec origin/main".into());
    }

    // Fichiers générés : la version distante fait foi.
    for f in GENERATED {
        if blob_at(path, "HEAD", f).is_some() {
            let _ = git(path, &["checkout", "HEAD", "--", f]);
        }
    }

    // Fichiers non suivis apportés par Syncthing et ajoutés par origin :
    // identiques, ils seront recréés par git ; différents, on s'arrête.
    let added = git(path, &["diff", "--name-only", "-z", "--diff-filter=A", "HEAD", "origin/main"])?;
    for f in split_z(&added) {
        let full = path.join(f);
        if !full.is_file() || git(path, &["ls-files", "--error-unmatch", "--", f]).is_ok() {
            continue;
        }
        let local = git(path, &["hash-object", "--", f])?;
        if Some(local.trim().to_string()) != blob_at(path, "origin/main", f) {
            return Err(format!("{f} : fichier local non suivi, différent de celui d'origin/main — à arbitrer"));
        }
        std::fs::remove_file(&full).map_err(|e| format!("{f}: {e}"))?;
    }

    // Modifications locales sur des fichiers qu'origin modifie aussi :
    // identiques à origin (cas Syncthing), on les rend à git qui les
    // rapportera ; différentes, c'est un vrai conflit et on s'arrête avant
    // de toucher à quoi que ce soit (l'autostash les remettrait en conflit).
    let upstream = git(path, &["diff", "--name-only", "-z", "HEAD", "origin/main"])?;
    let upstream: HashSet<&str> = split_z(&upstream).collect();
    let local = git(path, &["diff", "--name-only", "-z", "HEAD"])?;
    let mut clash = Vec::new();
    for f in split_z(&local).filter(|f| upstream.contains(f)) {
        let theirs = blob_at(path, "origin/main", f);
        let mine = if path.join(f).is_file() {
            git(path, &["hash-object", "--", f]).ok().map(|s| s.trim().to_string())
        } else {
            None
        };
        if mine == theirs {
            git_raw(path, &["checkout", "HEAD", "--", f]).or_else(|_| git_raw(path, &["rm", "--cached", "--quiet", "--", f]))?;
        } else {
            clash.push(f.to_string());
        }
    }
    if !clash.is_empty() {
        return Err(format!(
            "modifications locales en conflit avec origin/main, rien n'a été touché : {}",
            clash.join(", ")
        ));
    }

    let ahead: usize = git(path, &["rev-list", "--count", "origin/main..HEAD"])?
        .trim()
        .parse()
        .unwrap_or(0);
    let behind = git(path, &["rev-list", "--count", "HEAD..origin/main"])?.trim().to_string();

    if ahead > 0 {
        let diff = git(path, &["diff", "--name-only", "-z", "HEAD", "origin/main"])?;
        if split_z(&diff).all(|f| benign_diff(path, f)) {
            git(path, &["reset", "--keep", "origin/main"])
                .map_err(|e| format!("alignement sur origin/main refusé : {e}"))?;
            return Ok(format!("{ahead} commit(s) local(aux) doublon(s) d'origin abandonné(s), aligné sur origin/main"));
        }
    }

    if ahead == 0 {
        fast_forward(path)?;
        return Ok(format!("rattrapé origin/main ({behind} commit(s))"));
    }

    match git(path, &["rebase", "--autostash", "origin/main"]) {
        Ok(_) => Ok(format!("rattrapé origin/main ({behind} commit(s))")),
        Err(e) => {
            let _ = git(path, &["rebase", "--abort"]);
            Err(format!("conflit en rattrapant origin/main, rebase annulé : {e}"))
        }
    }
}

/// `git` sans recomposition NFC des chemins passés en argument : sous macOS
/// avec `core.precomposeunicode=true`, git transformerait un chemin NFD en
/// son jumeau NFC et agirait sur le mauvais fichier (TT3599).
fn git_raw(path: &Path, args: &[&str]) -> Result<String, String> {
    let mut all = vec!["-c", "core.precomposeunicode=false"];
    all.extend_from_slice(args);
    git(path, &all)
}

/// Avance rapide sur origin/main sans jamais laisser git supprimer un
/// chemin NFD (TT3599). Sous APFS, NFD et NFC désignent le même fichier :
/// `merge --ff-only` ou `rebase` effaceraient le NFC en retirant le NFD, ou
/// refuseraient en le voyant présent sur le disque. On retire donc les
/// jumeaux NFD de l'index seulement, on déplace HEAD (`reset --soft`), puis
/// on n'écrit que les fichiers réellement modifiés par origin.
fn fast_forward(path: &Path) -> Result<(), String> {
    let index = git(path, &["ls-files", "-z"])?;
    let index: HashSet<&str> = split_z(&index).collect();
    let gone = git(path, &["diff", "--name-only", "-z", "--diff-filter=D", "HEAD", "origin/main"])?;
    for f in split_z(&gone) {
        let twin = nfc(f);
        if twin != f && index.contains(twin.as_str()) {
            git_raw(path, &["rm", "--cached", "--quiet", "--", f])?;
        }
    }

    let todo = git(path, &["diff", "--name-only", "-z", "--cached", "origin/main"])?;
    git(path, &["reset", "--soft", "origin/main"])?;
    for f in split_z(&todo) {
        if blob_at(path, "HEAD", f).is_some() {
            git_raw(path, &["checkout", "HEAD", "--", f])?;
        } else {
            git_raw(path, &["rm", "--cached", "--quiet", "--", f])?;
            let _ = std::fs::remove_file(path.join(f));
        }
    }
    Ok(())
}

/// Chemins NFD suivis dont le jumeau NFC est suivi avec le même contenu
/// (TT3593, commits macOS sans `core.precomposeunicode`). Erreur si le
/// contenu diffère.
fn nfd_twins(path: &Path) -> Result<Vec<(String, String)>, String> {
    let listing = git(path, &["ls-files", "-s", "-z"])?;
    let index: std::collections::HashMap<String, String> = split_z(&listing)
        .filter_map(|l| {
            let (meta, file) = l.split_once('\t')?;
            Some((file.to_string(), meta.split(' ').nth(1)?.to_string()))
        })
        .collect();

    let mut twins = Vec::new();
    for (file, blob) in &index {
        let twin = nfc(file);
        if twin == *file {
            continue;
        }
        let Some(twin_blob) = index.get(&twin) else { continue };
        if twin_blob != blob {
            return Err(format!("{twin} existe sous deux formes Unicode (NFC/NFD) au contenu différent — à arbitrer"));
        }
        twins.push((file.clone(), twin));
    }
    Ok(twins)
}

/// Retire de l'index les jumeaux NFD (voir `nfd_twins`) sans toucher au
/// disque, et les exclut localement. Renvoie le nombre de doublons retirés.
fn drop_nfd_twins(path: &Path) -> Result<usize, String> {
    let twins = nfd_twins(path)?;
    for (file, _) in &twins {
        git_raw(path, &["rm", "--cached", "--quiet", "--", file])?;
        exclude_locally(path, file)?;
    }
    Ok(twins.len())
}

/// Le merge du commit qui retire un jumeau NFD de l'index l'efface du disque.
/// Sur un poste dont `~/dev` est synchronisé par Syncthing, cette
/// suppression partirait vers macOS, où elle effacerait le fichier NFC.
/// On remet donc le disque dans son état d'avant (copie du jumeau NFC).
fn restore_nfd_on_disk(path: &Path, twins: &[(String, String)]) {
    for (file, twin) in twins {
        let (a, b) = (path.join(file), path.join(twin));
        if !a.exists() && b.is_file() {
            let _ = std::fs::copy(&b, &a);
        }
    }
}

/// Ajoute un chemin exact à `.git/info/exclude`. Ce fichier est local au
/// poste : `.git` n'étant pas synchronisé par Syncthing, rien ne se propage
/// aux autres postes. Sur un poste mixte Linux/macOS, on ne supprime jamais
/// un jumeau NFD du disque : sous APFS, NFD et NFC désignent le même
/// fichier, et Syncthing y propagerait la suppression.
fn exclude_locally(path: &Path, file: &str) -> Result<(), String> {
    let rel = git(path, &["rev-parse", "--git-path", "info/exclude"])?;
    let exclude = path.join(rel.trim());
    let mut pattern = String::from("/");
    for c in file.chars() {
        if matches!(c, '\\' | '*' | '?' | '[' | '!' | '#') {
            pattern.push('\\');
        }
        pattern.push(c);
    }
    let current = std::fs::read_to_string(&exclude).unwrap_or_default();
    if current.lines().any(|l| l == pattern) {
        return Ok(());
    }
    if let Some(dir) = exclude.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let mut content = current;
    if !content.is_empty() && !content.ends_with('\n') {
        content.push('\n');
    }
    content.push_str(&pattern);
    content.push('\n');
    std::fs::write(&exclude, content).map_err(|e| format!("{}: {e}", exclude.display()))
}

/// Étape franchie par `git_ship`.
pub struct ShipStep {
    pub step: &'static str,
    pub message: String,
}

/// Flow `ship` (TT3593) : sync origin → branche si on est sur main →
/// commit → merge dans main → push. S'arrête à la première erreur et
/// renvoie les étapes franchies. Ok(None) : rien à expédier.
pub fn git_ship(
    path: &Path,
    message: &str,
    branch: Option<&str>,
    steps: &mut Vec<ShipStep>,
) -> Result<Option<usize>, String> {
    let mut step = |s: &'static str, m: String| steps.push(ShipStep { step: s, message: m });

    step("sync", git_sync_origin(path)?);

    let dirty = git(path, &["status", "--porcelain", "--", ".", SYNC_CONFLICT_EXCLUDE])?;
    if dirty.trim().is_empty() {
        return Ok(None);
    }

    let current = git(path, &["rev-parse", "--abbrev-ref", "HEAD"])?.trim().to_string();
    let feature = if current == "main" || current == "master" {
        let name = branch.ok_or("sur main : --branch <feature/...|fix/...> requis")?;
        step("new-branch", git_new_branch(path, name)?);
        name.to_string()
    } else {
        current
    };

    let twins = nfd_twins(path)?;
    step("commit", git_commit(path, message, &[])?);
    let merged = git_merge_into_main(path, &feature);
    restore_nfd_on_disk(path, &twins);
    step("merge-main", merged?);
    let (msg, cleaned) = git_push_main(path)?;
    step("push", msg);
    Ok(Some(cleaned))
}
