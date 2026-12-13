use serde::Deserialize;

use super::models::{optional_integer, provider_flag};

#[derive(Clone, Debug)]
pub struct TaskRow {
    pub id: i64,
    pub owner_id: i64,
    pub title: String,
    pub section_id: Option<i64>,
    pub due_at: Option<String>,
    pub status: Option<i64>,
    pub assigned_at: Option<String>,
    pub linked_assignment_id: Option<i64>,
}

#[derive(Clone, Debug)]
pub struct NewTask {
    pub title: String,
    pub section_id: Option<i64>,
    pub due_at: Option<String>,
    pub status: i64,
}

#[derive(Default, Debug)]
pub struct TaskPatch {
    pub title: Option<String>,
    pub section_id: Option<Option<i64>>,
    pub due_at: Option<Option<String>>,
    pub status: Option<i64>,
}

impl TaskPatch {
    pub fn apply(self, row: &mut TaskRow) {
        if let Some(title) = self.title {
            row.title = title;
        }
        if let Some(section) = self.section_id {
            if section != row.section_id {
                row.linked_assignment_id = None;
            }
            row.section_id = section;
        }
        if let Some(due_at) = self.due_at {
            row.due_at = due_at;
        }
        if let Some(status) = self.status {
            row.status = Some(status);
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CenterTaskRow {
    #[serde(default, deserialize_with = "provider_flag")]
    pub user_task_ind: Option<bool>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub user_task_id: Option<i64>,
    pub short_description: Option<String>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub section_id: Option<i64>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub assignment_id: Option<i64>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub task_status: Option<i64>,
    pub date_due: Option<String>,
    pub date_assigned: Option<String>,
}
