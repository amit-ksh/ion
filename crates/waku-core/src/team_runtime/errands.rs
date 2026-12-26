//! Working for another computer: take its files, run its agent in a copy of
//! them, and hand back what changed. Nobody has to stay connected meanwhile.
use std::io::{Read as _, Seek as _, SeekFrom, Write as _};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use waku_protocol::errand::*;

use super::agent_run::{AgentRun, WorkFolder};
use super::*;
use crate::errand_files as files;

const MAX_ERRANDS: usize = 8;
/// Files nobody came back for.
const FORGOTTEN_AFTER: Duration = Duration::from_secs(14 * 24 * 60 * 60);

pub(super) struct ErrandJob {
    cancelled: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// What stays on disk, so an answer outlives this daemon.
#[derive(serde::Deserialize, serde::Serialize)]
struct Kept {
    project: Uuid,
    commit: String,
    folder: PathBuf,
    /// Set once the agent is finished.
    outcome: Option<ErrandState>,
    result: Option<String>,
}

impl TeamRuntime {
    fn errands_folder(&self) -> PathBuf {
        self.control.path().with_file_name("errands")
    }
    fn errand_file(&self, id: Uuid, kind: &str) -> PathBuf {
        self.errands_folder().join(format!("{id}.{kind}"))
    }
    fn errand_copy(&self, id: Uuid) -> PathBuf {
        self.errands_folder().join("work").join(id.to_string())
    }
    /// One repository per project of another computer.
    fn errand_repository(&self, project: Uuid) -> PathBuf {
        self.errands_folder()
            .join("projects")
            .join(project.to_string())
    }
    fn kept(&self, id: Uuid) -> Result<Option<Kept>> {
        match std::fs::read(self.errand_file(id, "json")) {
            Ok(bytes) => Ok(Some(serde_json::from_slice(&bytes)?)),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }
    fn keep(&self, id: Uuid, kept: &Kept) -> Result<()> {
        let file = self.errand_file(id, "json");
        let part = file.with_extension("part");
        std::fs::write(&part, serde_json::to_vec(kept)?)?;
        std::fs::rename(part, file)?;
        Ok(())
    }
    fn errand_working(&self, id: Uuid) -> bool {
        self.errand_jobs
            .lock()
            .get(&id)
            .is_some_and(|job| !job.thread.is_finished())
    }

    pub(crate) fn errand(self: &Arc<Self>, request: ErrandRequest) -> Result<ErrandReply> {
        Ok(match request {
            ErrandRequest::Known { project_id } => ErrandReply::Known {
                commit: files::known(&self.errand_repository(project_id), project_id),
            },
            ErrandRequest::Receive { id, offset, data } => {
                let bytes = BASE64.decode(data).context("The files arrived damaged")?;
                ensure!(
                    bytes.len() <= PART && offset + bytes.len() as u64 <= MAX_FILES,
                    "This project is larger than 1 GB"
                );
                std::fs::create_dir_all(self.errands_folder())?;
                let mut file = std::fs::OpenOptions::new()
                    .create(true)
                    .write(true)
                    .truncate(offset == 0)
                    .open(self.errand_file(id, "bundle"))?;
                ensure!(
                    file.seek(SeekFrom::End(0))? == offset,
                    "A part of the files is missing"
                );
                file.write_all(&bytes)?;
                ErrandReply::Ok
            }
            ErrandRequest::Start { errand } => {
                self.start_errand(*errand)?;
                ErrandReply::Ok
            }
            ErrandRequest::Look { id } => ErrandReply::State {
                state: if self.errand_working(id) {
                    ErrandState::Working
                } else {
                    // Without an outcome this daemon stopped in the middle.
                    self.kept(id)?
                        .and_then(|kept| kept.outcome)
                        .unwrap_or(ErrandState::Unknown)
                },
            },
            ErrandRequest::Stop { id } => {
                if let Some(job) = self.errand_jobs.lock().get(&id) {
                    job.cancelled.store(true, Ordering::Release);
                }
                ErrandReply::Ok
            }
            ErrandRequest::Pack { id } => self.pack_errand(id)?,
            ErrandRequest::Take { id, offset } => {
                let mut file = std::fs::File::open(self.errand_file(id, "result"))?;
                file.seek(SeekFrom::Start(offset))?;
                let mut bytes = Vec::new();
                file.take(PART as u64).read_to_end(&mut bytes)?;
                ErrandReply::Part {
                    data: BASE64.encode(bytes),
                }
            }
            ErrandRequest::Forget { id } => {
                self.forget_errand(id)?;
                ErrandReply::Ok
            }
        })
    }

    fn start_errand(self: &Arc<Self>, mut errand: Errand) -> Result<()> {
        let id = errand.id;
        let mut jobs = self.errand_jobs.lock();
        jobs.retain(|_, job| !job.thread.is_finished());
        // Asked again after a lost answer: it already runs, or ran.
        if jobs.contains_key(&id) || self.kept(id)?.is_some() {
            return Ok(());
        }
        ensure!(
            jobs.len() < MAX_ERRANDS,
            "This computer already works on {MAX_ERRANDS} tasks for others"
        );
        // Sign-ins and other computers mean something only where they were set
        // up. This computer uses its own.
        errand.agent.account_id = None;
        errand.agent.execution = AgentExecution::default();
        std::fs::create_dir_all(self.errands_folder())?;
        self.executor
            .prepared(&self.errands_folder(), &errand.agent)?;
        let repository = self.errand_repository(errand.project_id);
        files::receiving_repository(&repository)?;
        let bundle = self.errand_file(id, "bundle");
        if bundle.is_file() {
            files::unpack(&repository, id, &errand.commit, &bundle)?;
            let _ = std::fs::remove_file(bundle);
        }
        files::remember(&repository, errand.project_id, id, &errand.commit);
        let copy = self.errand_copy(id);
        std::fs::create_dir_all(self.errands_folder().join("work"))?;
        let branch = format!("ion/{id}");
        files::work_copy(&repository, &copy, &branch, &errand.commit)?;
        let folder = files::inside(&copy, &errand.folder)?;
        self.keep(
            id,
            &Kept {
                project: errand.project_id,
                commit: errand.commit.clone(),
                folder: folder.clone(),
                outcome: None,
                result: None,
            },
        )?;
        self.show_errand_project(&errand, &repository)?;
        let cancelled = Arc::new(AtomicBool::new(false));
        let (runtime, cancel) = (self.clone(), cancelled.clone());
        let thread = thread::Builder::new()
            .name(format!("ion-errand-{id}"))
            .spawn(move || {
                let result = runtime.run_agent_in_thread(
                    AgentRun {
                        thread: id,
                        runtime_id: errand.runtime_id,
                        project_id: errand.project_id,
                        title: errand.title,
                        agent: &errand.agent,
                        prompt: errand.prompt,
                        folder: &WorkFolder {
                            path: folder,
                            branch: Some(branch),
                        },
                        resume: false,
                        reading: false,
                    },
                    &cancel,
                );
                if runtime.stopping.load(Ordering::Acquire) {
                    return;
                }
                let outcome = match result {
                    Ok(answer) => ErrandState::Done { answer },
                    Err(error) => ErrandState::Failed {
                        reason: bounded_reason(&error),
                    },
                };
                let saved = runtime.kept(id).and_then(|kept| {
                    let mut kept = kept.context("The errand was removed")?;
                    kept.outcome = Some(outcome);
                    runtime.keep(id, &kept)
                });
                if let Err(error) = saved {
                    eprintln!("Errand result: {error:#}");
                }
            })?;
        jobs.insert(id, ErrandJob { cancelled, thread });
        Ok(())
    }

    /// Someone who opens this computer sees what it works on.
    fn show_errand_project(&self, errand: &Errand, repository: &Path) -> Result<()> {
        let mut state = self.state.lock();
        if state
            .projects
            .iter()
            .any(|project| project.id == errand.project_id)
        {
            return Ok(());
        }
        let mut project = Project::from_path(repository.to_path_buf());
        project.id = errand.project_id;
        project.name = errand.project_name.chars().take(120).collect();
        state.projects.push(project);
        self.store.save(&mut state)?;
        Ok(())
    }

    fn pack_errand(&self, id: Uuid) -> Result<ErrandReply> {
        ensure!(!self.errand_working(id), "The agent is still working");
        let mut kept = self.kept(id)?.context("Nothing is known about this work")?;
        let file = self.errand_file(id, "result");
        let commit = files::snapshot(&kept.folder, Some(&kept.commit))?;
        if commit == kept.commit {
            return Ok(ErrandReply::Packed {
                commit: None,
                size: 0,
            });
        }
        let repository = self.errand_repository(kept.project);
        let size = files::pack(&repository, id, &commit, Some(&kept.commit), &file)?;
        ensure!(size <= MAX_FILES, "The result is larger than 1 GB");
        kept.result = Some(commit.clone());
        self.keep(id, &kept)?;
        Ok(ErrandReply::Packed {
            commit: Some(commit),
            size,
        })
    }

    fn forget_errand(&self, id: Uuid) -> Result<()> {
        ensure!(!self.errand_working(id), "The agent is still working");
        if let Some(kept) = self.kept(id)? {
            let repository = self.errand_repository(kept.project);
            files::remove_work_copy(&repository, &self.errand_copy(id), &format!("ion/{id}"));
            // Whoever asked has the result now, so the next errand can start
            // from it.
            let latest = kept.result.as_deref().unwrap_or(&kept.commit);
            files::remember(&repository, kept.project, id, latest);
        }
        for kind in ["bundle", "result", "json"] {
            let _ = std::fs::remove_file(self.errand_file(id, kind));
        }
        Ok(())
    }

    /// Clear away what nobody asked about for two weeks.
    pub(super) fn sweep_errands(&self) {
        let Ok(entries) = std::fs::read_dir(self.errands_folder()) else {
            return;
        };
        for entry in entries.flatten() {
            let old = entry
                .metadata()
                .and_then(|data| data.modified())
                .ok()
                .and_then(|at| at.elapsed().ok())
                .is_some_and(|age| age > FORGOTTEN_AFTER);
            let id = entry
                .path()
                .file_stem()
                .and_then(|name| name.to_str()?.parse::<Uuid>().ok());
            if let (true, Some(id)) = (old, id)
                && let Err(error) = self.forget_errand(id)
            {
                eprintln!("Old errand {id}: {error:#}");
            }
        }
    }
    pub(super) fn stop_errands(&self) {
        for job in self.errand_jobs.lock().values() {
            job.cancelled.store(true, Ordering::Release);
        }
    }
}
