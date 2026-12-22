//! The order of the project tabs and their groups.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Slot {
    Project(PathBuf),
    Group { name: String, projects: Vec<PathBuf>, last: usize },
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Workspace {
    pub slots: Vec<Slot>,
    pub open: Option<PathBuf>,
    groups_made: usize,
}

impl Slot {
    pub fn projects(&self) -> &[PathBuf] {
        match self {
            Slot::Project(project) => std::slice::from_ref(project),
            Slot::Group { projects, .. } => projects,
        }
    }
}

impl Workspace {
    pub fn projects(&self) -> impl Iterator<Item = &PathBuf> {
        self.slots.iter().flat_map(Slot::projects)
    }

    /// Where a project is: its slot.
    pub fn slot_of(&self, project: &Path) -> Option<usize> {
        self.slots.iter().position(|slot| slot.projects().iter().any(|it| it == project))
    }

    pub fn go(&mut self, project: &Path) {
        let Some(slot) = self.slot_of(project) else { return };
        if let Slot::Group { projects, last, .. } = &mut self.slots[slot] {
            *last = projects.iter().position(|it| it == project).unwrap_or(0);
        }
        self.open = Some(project.to_path_buf());
    }

    pub fn add(&mut self, project: PathBuf) {
        if self.slot_of(&project).is_none() {
            self.slots.push(Slot::Project(project.clone()));
        }
        self.go(&project);
    }

    pub fn close(&mut self, project: &Path) {
        let Some(slot) = self.slot_of(project) else { return };
        self.take(project);
        if self.open.as_deref() != Some(project) {
            return;
        }
        self.open = None;
        let next = self.slots.get(slot).or(self.slots.last()).map(|slot| match slot {
            Slot::Project(project) => project.clone(),
            Slot::Group { projects, last, .. } => projects[*last].clone(),
        });
        if let Some(next) = next {
            self.go(&next);
        }
    }

    /// Takes a project out of its slot. A group that gets empty goes away.
    fn take(&mut self, project: &Path) {
        self.slots.retain_mut(|slot| match slot {
            Slot::Project(it) => it != project,
            Slot::Group { projects, last, .. } => {
                if let Some(at) = projects.iter().position(|it| it == project) {
                    projects.remove(at);
                    if *last >= at {
                        *last = last.saturating_sub(1);
                    }
                }
                !projects.is_empty()
            }
        });
    }

    /// Puts `project` next to `target`. Returns the slot of the group when a new one was made.
    pub fn join(&mut self, project: &Path, target: &Path) -> Option<usize> {
        let slot = self.slot_of(target)?;
        if project == target || self.slot_of(project)? == slot {
            return None;
        }
        self.take(project);
        let slot = self.slot_of(target)?;
        let mut made = None;
        match &mut self.slots[slot] {
            Slot::Group { projects, .. } => projects.push(project.to_path_buf()),
            Slot::Project(_) => {
                self.groups_made += 1;
                self.slots[slot] = Slot::Group {
                    name: format!("New group {}", self.groups_made),
                    projects: vec![target.to_path_buf(), project.to_path_buf()],
                    last: 0,
                };
                made = Some(slot);
            }
        }
        self.go(project);
        made
    }

    pub fn move_out(&mut self, project: &Path) {
        let Some(slot) = self.slot_of(project) else { return };
        if !matches!(self.slots[slot], Slot::Group { .. }) {
            return;
        }
        let count = self.slots.len();
        self.take(project);
        let after = if self.slots.len() < count { slot } else { slot + 1 };
        self.slots.insert(after, Slot::Project(project.to_path_buf()));
        self.go(project);
    }

    pub fn ungroup(&mut self, slot: usize) {
        if let Some(Slot::Group { projects, .. }) = self.slots.get(slot) {
            let projects: Vec<_> = projects.iter().cloned().map(Slot::Project).collect();
            self.slots.splice(slot..=slot, projects);
        }
    }

    pub fn rename(&mut self, slot: usize, name: &str) {
        if let Some(Slot::Group { name: old, .. }) = self.slots.get_mut(slot)
            && !name.trim().is_empty()
        {
            *old = name.trim().to_string();
        }
    }

    /// The folder name, with its parent when another open project has the same name.
    pub fn label(&self, project: &Path) -> String {
        let name = |path: &Path| path.file_name().unwrap_or(path.as_os_str()).to_string_lossy().into_owned();
        let label = name(project);
        match project.parent() {
            Some(parent) if self.projects().any(|it| it != project && name(it) == label) => {
                format!("{label} ({})", name(parent))
            }
            _ => label,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn workspace(names: &[&str]) -> Workspace {
        let mut workspace = Workspace::default();
        for name in names {
            workspace.add(path(name));
        }
        workspace
    }

    fn path(name: &str) -> PathBuf {
        Path::new("/code").join(name)
    }

    /// `a [Shop: b c*] d`, with a star on the open project.
    fn show(workspace: &Workspace) -> String {
        let name = |project: &PathBuf| {
            let open = if workspace.open.as_ref() == Some(project) { "*" } else { "" };
            format!("{}{open}", workspace.label(project))
        };
        let slots = workspace.slots.iter().map(|slot| match slot {
            Slot::Project(project) => name(project),
            Slot::Group { name: title, projects, .. } => {
                format!("[{title}: {}]", projects.iter().map(name).collect::<Vec<_>>().join(" "))
            }
        });
        slots.collect::<Vec<_>>().join(" ")
    }

    #[test]
    fn adding_a_project_opens_it_and_adding_it_again_only_goes_there() {
        let mut it = workspace(&["a", "b"]);
        assert_eq!(show(&it), "a b*");
        it.add(path("a"));
        assert_eq!(show(&it), "a* b");
    }

    #[test]
    fn joining_two_projects_makes_a_group_in_the_place_of_the_target() {
        let mut it = workspace(&["a", "b", "c"]);
        assert_eq!(it.join(&path("a"), &path("c")), Some(1));
        assert_eq!(show(&it), "b [New group 1: c a*]");
        assert_eq!(it.join(&path("b"), &path("a")), None);
        assert_eq!(show(&it), "[New group 1: c a b*]");
    }

    #[test]
    fn joining_a_project_with_itself_or_its_own_group_changes_nothing() {
        let mut it = workspace(&["a", "b"]);
        assert_eq!(it.join(&path("a"), &path("a")), None);
        assert_eq!(show(&it), "a b*");
        it.join(&path("a"), &path("b"));
        let before = it.clone();
        assert_eq!(it.join(&path("a"), &path("b")), None);
        assert_eq!(it, before);
    }

    #[test]
    fn a_project_leaves_its_group_and_lands_after_it() {
        let mut it = workspace(&["a", "b", "c"]);
        it.join(&path("b"), &path("a"));
        it.move_out(&path("a"));
        assert_eq!(show(&it), "[New group 1: b] a* c");
        it.move_out(&path("b"));
        assert_eq!(show(&it), "b* a c");
    }

    #[test]
    fn moving_the_only_project_out_leaves_no_empty_group() {
        let mut it = workspace(&["a", "b"]);
        it.join(&path("a"), &path("b"));
        it.close(&path("a"));
        it.join(&path("b"), &path("b"));
        it.move_out(&path("b"));
        assert_eq!(show(&it), "b*");
    }

    #[test]
    fn ungrouping_keeps_the_projects_and_the_open_one() {
        let mut it = workspace(&["a", "b", "c"]);
        it.join(&path("b"), &path("a"));
        it.go(&path("c"));
        it.ungroup(0);
        assert_eq!(show(&it), "a b c*");
    }

    #[test]
    fn closing_the_open_project_opens_the_one_in_its_place() {
        let mut it = workspace(&["a", "b", "c"]);
        it.go(&path("b"));
        it.close(&path("b"));
        assert_eq!(show(&it), "a c*");
        it.close(&path("c"));
        assert_eq!(show(&it), "a*");
        it.close(&path("a"));
        assert_eq!((it.slots.len(), it.open), (0, None));
    }

    #[test]
    fn closing_another_project_keeps_the_open_one() {
        let mut it = workspace(&["a", "b", "c"]);
        it.close(&path("a"));
        assert_eq!(show(&it), "b c*");
    }

    #[test]
    fn a_group_remembers_which_of_its_projects_was_open() {
        let mut it = workspace(&["a", "b", "c"]);
        it.join(&path("b"), &path("a"));
        it.go(&path("a"));
        it.go(&path("c"));
        assert!(matches!(&it.slots[0], Slot::Group { last: 0, .. }));
        it.go(&path("b"));
        assert!(matches!(&it.slots[0], Slot::Group { last: 1, .. }));
        it.close(&path("b"));
        assert!(matches!(&it.slots[0], Slot::Group { last: 0, .. }));
    }

    #[test]
    fn an_empty_name_does_not_rename_a_group() {
        let mut it = workspace(&["a", "b"]);
        it.join(&path("a"), &path("b"));
        it.rename(0, "  Shop ");
        it.rename(0, "   ");
        assert_eq!(show(&it), "[Shop: b a*]");
    }

    #[test]
    fn two_projects_with_the_same_folder_name_show_their_parents() {
        let mut it = workspace(&["one/web", "two/web"]);
        assert_eq!(it.label(&path("one/web")), "web (one)");
        it.close(&path("two/web"));
        assert_eq!(it.label(&path("one/web")), "web");
    }
}
