use super::*;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AssignmentDetail {
    #[serde(deserialize_with = "required_id")]
    pub assignment_index_id: i64,
    #[serde(default, deserialize_with = "optional_integer")]
    pub assignment_id: Option<i64>,
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    pub short_description: String,
    pub long_description: Option<String>,
    pub assignment_type: Option<String>,
    pub assignment_date: Option<String>,
    pub due_date: Option<String>,
    #[serde(default, deserialize_with = "optional_number")]
    pub max_points: Option<f64>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub major: Option<bool>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub dropbox_ind: Option<bool>,
    #[serde(default)]
    pub download_items: Vec<DownloadItem>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct DownloadItem {
    #[serde(deserialize_with = "required_id")]
    pub download_id: i64,
    pub friendly_file_name: String,
    /// Set for a file known by its place in its assignment's list.
    #[serde(skip)]
    pub place: Option<usize>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct StudentDetail {
    #[serde(deserialize_with = "required_id")]
    pub student_user_id: i64,
    #[serde(deserialize_with = "required_id")]
    pub assignment_index_id: i64,
    pub assignment_grade: Option<AssignmentGrade>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub center_status: Option<i64>,
    pub center_bucket: Option<String>,
    pub date_due: Option<String>,
    #[serde(default)]
    pub submission_results: Vec<SubmissionResult>,
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AssignmentGrade {
    #[serde(default, deserialize_with = "optional_integer")]
    pub assignment_status_type: Option<i64>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub late_ind: Option<bool>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub missing_ind: Option<bool>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub exempt_ind: Option<bool>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub incomplete_ind: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SubmissionResult {
    #[serde(deserialize_with = "required_id")]
    pub submission_id: i64,
    pub last_submit_date: Option<String>,
    pub last_saved_date: Option<String>,
    pub detail: Option<String>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub late_ind: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TopicRow {
    #[serde(rename = "TopicID", deserialize_with = "required_id")]
    pub topic_id: i64,
    #[serde(rename = "TopicIndexID", deserialize_with = "required_id")]
    pub topic_index_id: i64,
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    pub name: String,
    pub publish_date: Option<String>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub parent_topic_index_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct TopicItem {
    #[serde(deserialize_with = "required_id")]
    pub content_id: i64,
    #[serde(skip)]
    pub topic_scoped_identity: bool,
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    #[serde(rename = "TopicIndexID", deserialize_with = "required_id")]
    pub topic_index_id: i64,
    pub short_description: Option<String>,
    pub headline: Option<String>,
    pub long_description: Option<String>,
    pub url: Option<String>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub download_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AnnouncementRow {
    #[serde(deserialize_with = "required_id")]
    pub announcement_id: i64,
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    pub name: String,
    pub description: Option<String>,
    pub publish_date: Option<String>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub author_id: Option<i64>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct ClassroomData {
    #[serde(default)]
    pub assignments: Vec<AssignmentDetail>,
    #[serde(default)]
    pub student_details: Vec<StudentDetail>,
    #[serde(default)]
    pub topics: Vec<TopicRow>,
    #[serde(default)]
    pub topic_items: Vec<TopicItem>,
    #[serde(default)]
    pub announcements: Vec<AnnouncementRow>,
}

/// Assignment list row from the section endpoint. Student grade and progress
/// fields are deliberately excluded from the shared assignment mapping.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SectionAssignmentRow {
    #[serde(deserialize_with = "required_id")]
    pub assignment_index_id: i64,
    pub assignment_description: String,
    pub assignment_type: Option<String>,
    pub date_due: Option<String>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub major: Option<bool>,
}

impl SectionAssignmentRow {
    pub fn into_detail(self, section_id: i64) -> AssignmentDetail {
        AssignmentDetail {
            assignment_index_id: self.assignment_index_id,
            assignment_id: None,
            section_id,
            short_description: self.assignment_description,
            long_description: None,
            assignment_type: self.assignment_type,
            assignment_date: None,
            due_date: self.date_due,
            max_points: None,
            major: self.major,
            dropbox_ind: None,
            download_items: Vec::new(),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct CenterAssignmentRow {
    #[serde(default, deserialize_with = "optional_integer")]
    pub assignment_index_id: Option<i64>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub user_task_ind: Option<bool>,
    pub date_due: Option<String>,
    #[serde(default, deserialize_with = "optional_integer")]
    pub assignment_status_type: Option<i64>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub late_ind: Option<bool>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub missing_ind: Option<bool>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub exempt_ind: Option<bool>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub incomplete_ind: Option<bool>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase", bound(deserialize = "T: Deserialize<'de>"))]
pub struct AssignmentCenter<T = CenterAssignmentRow> {
    #[serde(default)]
    pub missing: Vec<T>,
    #[serde(default)]
    pub overdue: Vec<T>,
    #[serde(default)]
    pub due_today: Vec<T>,
    #[serde(default)]
    pub due_tomorrow: Vec<T>,
    #[serde(default)]
    pub due_this_week: Vec<T>,
    #[serde(default)]
    pub due_next_week: Vec<T>,
    #[serde(default)]
    pub due_after_next_week: Vec<T>,
    #[serde(default)]
    pub past_this_week: Vec<T>,
    #[serde(default)]
    pub past_last_week: Vec<T>,
    #[serde(default)]
    pub past_before_last_week: Vec<T>,
}

impl<T> AssignmentCenter<T> {
    pub fn buckets(self) -> [(&'static str, Vec<T>); 10] {
        [
            ("Missing", self.missing),
            ("Overdue", self.overdue),
            ("DueToday", self.due_today),
            ("DueTomorrow", self.due_tomorrow),
            ("DueThisWeek", self.due_this_week),
            ("DueNextWeek", self.due_next_week),
            ("DueAfterNextWeek", self.due_after_next_week),
            ("PastThisWeek", self.past_this_week),
            ("PastLastWeek", self.past_last_week),
            ("PastBeforeLastWeek", self.past_before_last_week),
        ]
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SchoolTopicRow {
    #[serde(rename = "TopicID", deserialize_with = "required_id")]
    pub topic_id: i64,
    #[serde(rename = "TopicIndexID", deserialize_with = "required_id")]
    pub topic_index_id: i64,
    pub name: String,
    pub publish_date: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SchoolTopicItem {
    #[serde(default, deserialize_with = "optional_integer")]
    pub content_index_id: Option<i64>,
    pub short_description: Option<String>,
    pub headline: Option<String>,
    pub long_description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SchoolAnnouncement {
    #[serde(deserialize_with = "required_id")]
    pub id: i64,
    pub name: String,
    pub description: Option<String>,
    pub publish_date: Option<String>,
}

/// A file as the student detail response lists it.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SchoolDownloadItem {
    pub friendly_file_name: Option<String>,
    pub short_description: Option<String>,
    pub download_url: Option<String>,
}

impl SchoolDownloadItem {
    pub fn name(&self) -> String {
        [&self.friendly_file_name, &self.short_description]
            .into_iter()
            .flatten()
            .map(|name| name.trim())
            .find(|name| !name.is_empty())
            .unwrap_or("Attached file")
            .to_owned()
    }
}

/// Shared assignment fields selected from the student detail response.
#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SchoolAssignmentDetail {
    #[serde(deserialize_with = "required_id")]
    pub assignment_index_id: i64,
    #[serde(default, deserialize_with = "optional_integer")]
    pub assignment_id: Option<i64>,
    pub short_description: Option<String>,
    pub long_description: Option<String>,
    pub assignment_date: Option<String>,
    #[serde(default, deserialize_with = "optional_number")]
    pub max_points: Option<f64>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub dropbox_ind: Option<bool>,
    #[serde(default, deserialize_with = "list_or_none")]
    pub download_items: Vec<SchoolDownloadItem>,
}
