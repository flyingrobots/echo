// SPDX-License-Identifier: Apache-2.0
// © James Ross Ω FLYING•ROBOTS <https://github.com/flyingrobots>

//! Repository-side claim protocol. The isolated ref namespace exercises the
//! authority boundary before deployment. It cannot advance a GitHub branch.
use std::{
    io::{self, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

const CLAIM: &str = "refs/echo/publication/claim";
const TARGET: &str = "refs/echo/publication/target";
const OPEN: &str = "refs/echo/publication/open-prs";

/// Both paths enter through the same claim.
#[derive(Clone, Copy, Debug)]
pub enum Route {
    Batch,
    Urgent,
}

/// Authority returned only to the executor that won the compare-and-swap.
#[derive(Debug, PartialEq, Eq)]
pub struct Attempt(String);

/// Repository controlled by the trusted integration service.
#[derive(Clone)]
pub struct Repository {
    root: PathBuf,
}

fn check(ok: bool) -> io::Result<()> {
    if ok {
        Ok(())
    } else {
        Err(io::Error::other("publication precondition failed"))
    }
}
fn oid(value: &str) -> io::Result<&str> {
    check(matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit()))?;
    Ok(value)
}

struct State {
    tip: String,
    attempt: String,
    expires: u64,
    base: String,
    candidate: String,
    route: String,
    phase: String,
}

impl State {
    fn read(repo: &Repository) -> io::Result<Self> {
        let tip = repo.read(CLAIM)?;
        let body = repo.git(&["cat-file", "blob", &tip], "")?;
        let fields = body.split_whitespace().collect::<Vec<_>>();
        let [phase, attempt, deadline, base, candidate, route, parent] = fields.as_slice() else {
            return Err(io::Error::other("unknown claim"));
        };
        check(matches!(*phase, "held" | "selected" | "published" | "idle"))?;
        check(matches!(*route, "batch" | "urgent"))?;
        oid(parent)?;
        Ok(Self {
            tip,
            attempt: oid(attempt)?.into(),
            expires: deadline.parse().map_err(io::Error::other)?,
            base: oid(base)?.into(),
            candidate: oid(candidate)?.into(),
            route: route.to_string(),
            phase: phase.to_string(),
        })
    }
    fn authorized(&self, owner: &Attempt, now: u64) -> io::Result<()> {
        check(self.phase != "idle" && self.attempt == owner.0 && now < self.expires)
    }

    // The old claim, publication target and open-PR inventory are all
    // compared in the same ref transaction, including on recovery.
    fn save(&self, repo: &Repository, phase: &str) -> io::Result<()> {
        let next = repo.blob(&format!(
            "{} {} {} {} {} {} {}",
            phase, self.attempt, self.expires, self.base, self.candidate, self.route, self.tip
        ))?;
        let current = if self.phase == "published" {
            &self.candidate
        } else {
            &self.base
        };
        let target = if phase == "published" && self.phase == "selected" {
            format!("update {TARGET} {} {current}", self.candidate)
        } else {
            format!("verify {TARGET} {current}")
        };
        let empty = repo.empty()?;
        repo.git(&["update-ref","--stdin"],&format!("start\nverify {OPEN} {empty}\n{target}\nupdate {CLAIM} {next} {}\nprepare\ncommit\n",self.tip))?;
        Ok(())
    }

    fn issue(&mut self, repo: &Repository, now: u64, ttl: u64) -> io::Result<Attempt> {
        self.expires = now
            .checked_add(ttl)
            .filter(|end| *end > now)
            .ok_or_else(|| io::Error::other("invalid deadline"))?;
        self.attempt = repo.blob(&format!(
            "attempt {} {} {} {}",
            self.tip, self.route, now, self.expires
        ))?;
        self.save(repo, &self.phase)?;
        Ok(Attempt(self.attempt.clone()))
    }
}

impl Repository {
    /// Open the authority. Missing inventory or target refs fail closed.
    pub fn open(root: PathBuf) -> io::Result<Self> {
        let repo = Self {
            root: root.canonicalize()?,
        };
        check(repo.git(&["rev-parse", "--is-bare-repository"], "")? == "true")?;
        Ok(repo)
    }
    fn git(&self, args: &[&str], input: &str) -> io::Result<String> {
        let mut child = Command::new("git")
            .arg("--git-dir")
            .arg(&self.root)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        child
            .stdin
            .take()
            .ok_or_else(|| io::Error::other("missing git input"))?
            .write_all(input.as_bytes())?;
        let result = child.wait_with_output()?;
        if !result.status.success() {
            return Err(io::Error::other(
                String::from_utf8_lossy(&result.stderr).into_owned(),
            ));
        }
        Ok(String::from_utf8(result.stdout)
            .map_err(io::Error::other)?
            .trim()
            .to_owned())
    }
    fn blob(&self, value: &str) -> io::Result<String> {
        self.git(&["hash-object", "-w", "--stdin"], value)
    }
    fn empty(&self) -> io::Result<String> {
        self.blob("no open publication PRs")
    }
    fn read(&self, name: &str) -> io::Result<String> {
        self.git(&["rev-parse", "--verify", name], "")
    }
    #[cfg(test)]
    fn cas(&self, name: &str, new: &str, old: Option<&str>) -> io::Result<()> {
        self.git(&["update-ref", name, new, old.unwrap_or("")], "")?;
        Ok(())
    }

    /// Reserve before selection. The service supplies time and lease length.
    pub fn acquire(&self, route: Route, now: u64, ttl: u64) -> io::Result<Attempt> {
        let tip = self.read(CLAIM)?;
        let base = self.read(TARGET)?;
        if tip != self.blob("idle")? {
            let state = State::read(self)?;
            check(state.tip == tip && state.phase == "idle")?;
        }
        let route = match route {
            Route::Batch => "batch",
            Route::Urgent => "urgent",
        };
        State {
            tip,
            attempt: String::new(),
            expires: 0,
            candidate: base.clone(),
            base,
            phase: "held".into(),
            route: route.into(),
        }
        .issue(self, now, ttl)
    }

    /// Freeze a candidate under a live attempt.
    pub fn select(&self, owner: &Attempt, now: u64, candidate: &str) -> io::Result<()> {
        let mut state = State::read(self)?;
        state.authorized(owner, now)?;
        check(state.phase == "held" && state.base != candidate)?;
        state.candidate = oid(candidate)?.into();
        self.git(&["cat-file", "-e", candidate], "")?;
        state.save(self, "selected")
    }

    /// Fence the final target transition with both attempt and checked identity.
    pub fn publish(&self, owner: &Attempt, now: u64, checked: &str) -> io::Result<()> {
        let state = State::read(self)?;
        state.authorized(owner, now)?;
        check(state.phase == "selected" && state.candidate == checked)?;
        state.save(self, "published")
    }

    /// Resume an expired transaction in its existing phase and rotate ownership.
    pub fn recover(&self, now: u64, ttl: u64) -> io::Result<Attempt> {
        let mut state = State::read(self)?;
        check(state.phase != "idle" && state.expires <= now)?;
        state.issue(self, now, ttl)
    }

    /// Release only after verifying the published identity and closed inventory.
    pub fn settle(&self, owner: &Attempt, now: u64) -> io::Result<()> {
        let state = State::read(self)?;
        state.authorized(owner, now)?;
        check(state.phase == "published")?;
        state.save(self, "idle")
    }

    /// A terminal transition before publication, with the base unchanged.
    pub fn abandon(&self, owner: &Attempt, now: u64) -> io::Result<()> {
        let state = State::read(self)?;
        state.authorized(owner, now)?;
        check(state.phase != "published")?;
        state.save(self, "idle")
    }
}

#[cfg(test)]
mod tests;
