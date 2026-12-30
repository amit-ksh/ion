//! Profiles: who you are working as. Each one remembers how its last task was
//! started — harness, model, access and the sign-in of every harness — and each
//! project remembers its profile. Nothing here changes a task that has started.
use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::model::{ProviderKind, RuntimeMode};
use crate::persistence::PersistedState;

pub const MAX_PROFILES: usize = 20;
const MAX_NAME: usize = 40;

/// How a new task starts.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct TaskDefaults {
    pub provider: ProviderKind,
    pub runtime_mode: RuntimeMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_tier: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context_window: Option<String>,
    /// The saved sign-in of each harness; one that is missing uses its own.
    #[serde(skip_serializing_if = "HashMap::is_empty")]
    pub accounts: HashMap<ProviderKind, Uuid>,
}

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
pub struct WorkProfile {
    pub id: Uuid,
    pub name: String,
    #[serde(default)]
    pub defaults: TaskDefaults,
}

/// Saved with the desktop's own state. Empty until the user makes a profile.
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(default)]
pub struct Profiles {
    pub list: Vec<WorkProfile>,
    pub active: Option<Uuid>,
    /// The profile each project was last worked on with.
    pub projects: HashMap<Uuid, Uuid>,
}
impl Profiles {
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
    pub fn active(&self) -> Option<&WorkProfile> {
        let id = self.active?;
        self.list.iter().find(|profile| profile.id == id)
    }
    /// The first letters of up to two words, for a small mark.
    pub fn initials(name: &str) -> String {
        name.split_whitespace()
            .filter_map(|word| word.chars().next())
            .take(2)
            .flat_map(char::to_uppercase)
            .collect()
    }
}

/// A usable name, or why it is not one.
fn checked_name(
    state: &PersistedState,
    name: &str,
    except: Option<Uuid>,
) -> Result<String, NameProblem> {
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    if name.is_empty() {
        return Err(NameProblem::Empty);
    }
    if name.chars().count() > MAX_NAME {
        return Err(NameProblem::TooLong);
    }
    let taken = state.profiles.list.iter().any(|profile| {
        Some(profile.id) != except && profile.name.to_lowercase() == name.to_lowercase()
    });
    if taken {
        Err(NameProblem::Taken)
    } else {
        Ok(name)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NameProblem {
    Empty,
    TooLong,
    Taken,
    TooMany,
}

impl PersistedState {
    fn task_defaults(&self) -> TaskDefaults {
        TaskDefaults {
            provider: self.last_provider,
            runtime_mode: self.last_runtime_mode,
            model: self.last_model.clone(),
            reasoning_effort: self.last_reasoning_effort.clone(),
            service_tier: self.last_service_tier.clone(),
            context_window: self.last_context_window.clone(),
            accounts: self.last_accounts.clone(),
        }
    }
    fn apply_task_defaults(&mut self, defaults: TaskDefaults) {
        self.last_provider = defaults.provider;
        self.last_runtime_mode = defaults.runtime_mode;
        self.last_model = defaults.model;
        self.last_reasoning_effort = defaults.reasoning_effort;
        self.last_service_tier = defaults.service_tier;
        self.last_context_window = defaults.context_window;
        self.last_accounts = defaults.accounts;
    }
    /// The active profile keeps what was chosen while it was in use.
    fn store_active_defaults(&mut self) {
        let defaults = self.task_defaults();
        if let Some(active) = self.profiles.active
            && let Some(profile) = self.profiles.list.iter_mut().find(|p| p.id == active)
        {
            profile.defaults = defaults;
        }
    }

    /// Adds a profile that starts from the current choices, and uses it. The
    /// first one also keeps today's choices under `everyday`, to come back to.
    pub fn add_profile(&mut self, name: &str, everyday: &str) -> Result<Uuid, NameProblem> {
        let name = checked_name(self, name, None)?;
        if self.profiles.list.len() >= MAX_PROFILES {
            return Err(NameProblem::TooMany);
        }
        let defaults = self.task_defaults();
        if self.profiles.list.is_empty() && name.to_lowercase() != everyday.to_lowercase() {
            let first = Uuid::new_v4();
            self.profiles.list.push(WorkProfile {
                id: first,
                name: everyday.to_owned(),
                defaults: defaults.clone(),
            });
            self.profiles.active = Some(first);
        }
        self.store_active_defaults();
        let id = Uuid::new_v4();
        self.profiles.list.push(WorkProfile { id, name, defaults });
        self.profiles.active = Some(id);
        Ok(id)
    }
    pub fn rename_profile(&mut self, id: Uuid, name: &str) -> Result<(), NameProblem> {
        let name = checked_name(self, name, Some(id))?;
        if let Some(profile) = self.profiles.list.iter_mut().find(|p| p.id == id) {
            profile.name = name;
        }
        Ok(())
    }
    /// Work as another profile. True when the choices for new tasks changed.
    pub fn switch_profile(&mut self, id: Uuid) -> bool {
        if self.profiles.active == Some(id) {
            return false;
        }
        let Some(next) = self.profiles.list.iter().find(|p| p.id == id) else {
            return false;
        };
        let defaults = next.defaults.clone();
        self.store_active_defaults();
        self.profiles.active = Some(id);
        self.apply_task_defaults(defaults);
        true
    }
    /// Projects of a removed profile go back to whatever is in use. Removing
    /// the one in use moves on to the first that is left.
    pub fn remove_profile(&mut self, id: Uuid) {
        if self.profiles.active == Some(id)
            && let Some(next) = self.profiles.list.iter().find(|p| p.id != id)
        {
            self.switch_profile(next.id);
        }
        self.profiles.list.retain(|profile| profile.id != id);
        self.profiles.projects.retain(|_, profile| *profile != id);
        // One profile is the same as none.
        if self.profiles.list.len() < 2 {
            self.profiles = Profiles::default();
        }
    }
    /// A project is always worked on with the profile chosen for it last.
    pub fn remember_project_profile(&mut self, project: Uuid) {
        if let Some(active) = self.profiles.active {
            self.profiles.projects.insert(project, active);
        }
    }
    /// Switch to the project's own profile, if it has one.
    pub fn use_project_profile(&mut self, project: Uuid) -> bool {
        self.profiles
            .projects
            .get(&project)
            .copied()
            .is_some_and(|profile| self.switch_profile(profile))
    }
    pub fn set_profile_account(&mut self, id: Uuid, provider: ProviderKind, account: Option<Uuid>) {
        let set = |accounts: &mut HashMap<ProviderKind, Uuid>| match account {
            Some(account) => {
                accounts.insert(provider, account);
            }
            None => {
                accounts.remove(&provider);
            }
        };
        if self.profiles.active == Some(id) {
            set(&mut self.last_accounts);
        }
        if let Some(profile) = self.profiles.list.iter_mut().find(|p| p.id == id) {
            set(&mut profile.defaults.accounts);
        }
    }
    /// What new tasks of this profile start with, including unsaved choices.
    pub fn profile_defaults(&self, id: Uuid) -> Option<TaskDefaults> {
        if self.profiles.active == Some(id) {
            return Some(self.task_defaults());
        }
        self.profiles
            .list
            .iter()
            .find(|profile| profile.id == id)
            .map(|profile| profile.defaults.clone())
    }
    /// What is written to disk: the active profile with its latest choices.
    pub(crate) fn saved_profiles(&self) -> Profiles {
        let mut profiles = self.profiles.clone();
        if let Some(active) = profiles.active
            && let Some(profile) = profiles.list.iter_mut().find(|p| p.id == active)
        {
            profile.defaults = self.task_defaults();
        }
        profiles
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state() -> PersistedState {
        let mut state = PersistedState::empty();
        state.last_provider = ProviderKind::Claude;
        state.last_model = Some("everyday-model".into());
        state
    }

    #[test]
    fn each_profile_remembers_its_own_choices() {
        let mut state = state();
        let account = Uuid::new_v4();
        let work = state.add_profile("  Work ", "Personal").unwrap();
        assert_eq!(state.profiles.list.len(), 2);
        assert_eq!(state.profiles.active().unwrap().name, "Work");
        // Choices made while working belong to the profile in use.
        state.last_provider = ProviderKind::Codex;
        state.last_model = Some("work-model".into());
        state.last_accounts.insert(ProviderKind::Codex, account);

        let personal = state.profiles.list[0].id;
        assert!(state.switch_profile(personal));
        assert_eq!(state.last_provider, ProviderKind::Claude);
        assert_eq!(state.last_model.as_deref(), Some("everyday-model"));
        assert!(state.last_accounts.is_empty());
        assert!(!state.switch_profile(personal));

        assert!(state.switch_profile(work));
        assert_eq!(state.last_model.as_deref(), Some("work-model"));
        assert_eq!(
            state.last_accounts.get(&ProviderKind::Codex),
            Some(&account)
        );
        // The file always holds the latest choices, without a switch first.
        state.last_model = Some("newer".into());
        let saved = state.saved_profiles();
        assert_eq!(saved.list[1].defaults.model.as_deref(), Some("newer"));
        let text = serde_json::to_string(&saved).unwrap();
        assert_eq!(serde_json::from_str::<Profiles>(&text).unwrap(), saved);
    }

    #[test]
    fn a_project_keeps_its_profile_and_a_removed_profile_lets_go() {
        let mut state = state();
        let project = Uuid::new_v4();
        state.remember_project_profile(project);
        assert!(state.profiles.projects.is_empty());
        let work = state.add_profile("Work", "Personal").unwrap();
        state.last_model = Some("work-model".into());
        state.remember_project_profile(project);
        let personal = state.profiles.list[0].id;
        state.switch_profile(personal);
        assert!(state.use_project_profile(project));
        assert_eq!(state.profiles.active, Some(work));
        assert!(!state.use_project_profile(Uuid::new_v4()));

        let third = state.add_profile("Client", "Personal").unwrap();
        state.remove_profile(third);
        assert_eq!(state.profiles.active, Some(personal));
        state.switch_profile(work);
        state.remove_profile(work);
        // Back to how it was before the first profile.
        assert!(state.profiles.is_empty());
        assert_eq!(state.last_model.as_deref(), Some("everyday-model"));
        assert!(!state.use_project_profile(project));
    }

    #[test]
    fn names_are_short_and_unique() {
        let mut state = state();
        assert_eq!(state.add_profile(" ", "Personal"), Err(NameProblem::Empty));
        let work = state.add_profile("Work", "Personal").unwrap();
        assert_eq!(
            state.add_profile("work", "Personal"),
            Err(NameProblem::Taken)
        );
        assert_eq!(
            state.rename_profile(work, "PERSONAL"),
            Err(NameProblem::Taken)
        );
        assert_eq!(state.rename_profile(work, "work"), Ok(()));
        assert_eq!(
            state.rename_profile(work, &"x".repeat(41)),
            Err(NameProblem::TooLong)
        );
        assert_eq!(Profiles::initials("Big client work"), "BC");
        // Naming the first profile like the everyday one makes just that one.
        let mut fresh = self::state();
        fresh.add_profile("Personal", "Personal").unwrap();
        assert_eq!(fresh.profiles.list.len(), 1);
    }

    #[test]
    fn a_sign_in_can_be_chosen_for_a_profile_that_is_not_in_use() {
        let mut state = state();
        let work = state.add_profile("Work", "Personal").unwrap();
        let personal = state.profiles.list[0].id;
        let account = Uuid::new_v4();
        state.set_profile_account(personal, ProviderKind::Claude, Some(account));
        assert!(state.last_accounts.is_empty());
        state.set_profile_account(work, ProviderKind::Claude, Some(account));
        assert_eq!(
            state.last_accounts.get(&ProviderKind::Claude),
            Some(&account)
        );
        state.set_profile_account(work, ProviderKind::Claude, None);
        assert!(state.profile_defaults(work).unwrap().accounts.is_empty());
        assert_eq!(state.profile_defaults(personal).unwrap().accounts.len(), 1);
    }
}
