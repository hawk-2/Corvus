use super::tasks::{NewTask, TaskPatch, TaskRow};
use serde::Deserialize;
use std::{collections::BTreeMap, sync::Arc};
use tokio::sync::Mutex;

use crate::{
    blackbaud::models::{
        Context,
        classroom::{
            AnnouncementRow, AssignmentDetail, ClassroomData, StudentDetail, TopicItem, TopicRow,
        },
        extras::{AcademicData, FileRow, GradeRow, MarkingPeriod, SectionInfo},
    },
    error::{Error, Result},
};

pub struct Download {
    pub name: String,
    pub media_type: Option<String>,
    pub bytes: Vec<u8>,
}

#[tonic::async_trait]
pub trait Upstream: Send + Sync {
    async fn context(&self) -> Result<Context>;

    async fn academic(&self) -> Result<AcademicData> {
        Err(Error::Unsupported("Academic details unavailable".into()))
    }

    async fn section_info(&self) -> Result<Vec<SectionInfo>> {
        Ok(self.academic().await?.section_info)
    }

    async fn terms(&self) -> Result<Vec<MarkingPeriod>> {
        self.academic()
            .await?
            .marking_periods
            .ok_or_else(|| Error::Unsupported("Marking periods unavailable".into()))
    }

    async fn classroom(&self) -> Result<ClassroomData> {
        Err(Error::Unsupported("Classroom data unavailable".into()))
    }

    async fn assignments(&self) -> Result<Vec<AssignmentDetail>> {
        Ok(self.classroom().await?.assignments)
    }

    async fn assignment(&self, id: &str) -> Result<AssignmentDetail> {
        self.assignments()
            .await?
            .into_iter()
            .find(|row| row.assignment_index_id.to_string() == id)
            .ok_or(Error::NotFound)
    }

    async fn student_assignments(&self) -> Result<(Vec<AssignmentDetail>, Vec<StudentDetail>)> {
        let data = self.classroom().await?;
        Ok((data.assignments, data.student_details))
    }

    async fn topics(&self) -> Result<Vec<TopicRow>> {
        Ok(self.classroom().await?.topics)
    }

    async fn topic_items(&self) -> Result<Vec<TopicItem>> {
        Ok(self.classroom().await?.topic_items)
    }

    async fn announcements(&self) -> Result<Vec<AnnouncementRow>> {
        Ok(self.classroom().await?.announcements)
    }

    async fn grades(&self) -> Result<Vec<GradeRow>> {
        Err(Error::Unsupported("Grades unavailable".into()))
    }

    async fn section_grades(&self, section_id: Option<&str>) -> Result<Vec<GradeRow>> {
        let mut grades = self.grades().await?;
        if let Some(section_id) = section_id {
            grades.retain(|row| row.section_id.to_string() == section_id);
        }
        Ok(grades)
    }

    async fn files(&self) -> Result<Vec<FileRow>> {
        Err(Error::Unsupported("Files unavailable".into()))
    }

    /// One file's name and bytes.
    async fn download(&self, id: &str) -> Result<Download> {
        let row = self
            .files()
            .await?
            .into_iter()
            .find(|row| row.download_id.to_string() == id)
            .ok_or(Error::NotFound)?;
        let bytes = row
            .fixture_text
            .ok_or_else(|| Error::Unsupported("File bytes unavailable".into()))?
            .into_bytes();
        if row
            .size_bytes
            .is_some_and(|size| size != bytes.len() as u64)
        {
            return Err(Error::InvalidResponse(
                "File size does not match file content".into(),
            ));
        }
        Ok(Download {
            name: row.friendly_file_name,
            media_type: row.media_type,
            bytes,
        })
    }

    async fn personal_tasks(&self) -> Result<Vec<TaskRow>> {
        Err(Error::Unsupported("Personal tasks unavailable".into()))
    }

    async fn create_task(&self, _: NewTask) -> Result<TaskRow> {
        Err(Error::Unsupported(
            "Personal task creation unavailable".into(),
        ))
    }

    async fn update_task(&self, _: i64, _: TaskPatch) -> Result<TaskRow> {
        Err(Error::Unsupported(
            "Personal task update unavailable".into(),
        ))
    }

    async fn delete_task(&self, _: i64) -> Result<()> {
        Err(Error::Unsupported(
            "Personal task deletion unavailable".into(),
        ))
    }

    async fn update_student_progress(&self, _: i64, _: i64, _: i64) -> Result<()> {
        Err(Error::Unsupported(
            "Student progress updates unavailable".into(),
        ))
    }

    fn school_web(&self) -> bool {
        false
    }

    fn fixture(&self) -> bool {
        false
    }

    fn fixture_domains(&self) -> Option<FixtureDomains> {
        None
    }
}

#[derive(Clone, Copy)]
pub struct FixtureDomains {
    pub academic: bool,
    pub terms: bool,
    pub classroom: bool,
    pub grades: bool,
    pub files: bool,
}

#[derive(Default)]
struct FixtureWrites {
    last_task_id: i64,
    tasks: BTreeMap<i64, TaskRow>,
    progress: BTreeMap<(i64, i64), i64>,
}

#[derive(Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct FixtureUpstream {
    #[serde(flatten)]
    context: Context,
    academic: Option<AcademicData>,
    classroom: Option<ClassroomData>,
    grades: Option<Vec<GradeRow>>,
    files: Option<Vec<FileRow>>,
    #[serde(skip)]
    writes: Arc<Mutex<FixtureWrites>>,
}

impl FixtureUpstream {
    pub fn new(context: Context) -> Self {
        Self {
            context,
            academic: None,
            classroom: None,
            grades: None,
            files: None,
            writes: Arc::default(),
        }
    }

    pub fn from_json(json: &str) -> Result<Self> {
        Ok(serde_json::from_str(json)?)
    }
}

#[tonic::async_trait]
impl Upstream for FixtureUpstream {
    async fn context(&self) -> Result<Context> {
        Ok(self.context.clone())
    }

    async fn academic(&self) -> Result<AcademicData> {
        self.academic
            .clone()
            .ok_or_else(|| Error::Unsupported("Academic details unavailable".into()))
    }

    async fn classroom(&self) -> Result<ClassroomData> {
        self.classroom
            .clone()
            .ok_or_else(|| Error::Unsupported("Classroom data unavailable".into()))
    }

    async fn grades(&self) -> Result<Vec<GradeRow>> {
        self.grades
            .clone()
            .ok_or_else(|| Error::Unsupported("Grades unavailable".into()))
    }

    async fn files(&self) -> Result<Vec<FileRow>> {
        self.files
            .clone()
            .ok_or_else(|| Error::Unsupported("Files unavailable".into()))
    }

    async fn personal_tasks(&self) -> Result<Vec<TaskRow>> {
        Ok(self.writes.lock().await.tasks.values().cloned().collect())
    }

    async fn create_task(&self, task: NewTask) -> Result<TaskRow> {
        let owner_id = self
            .context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .filter(|id| *id > 0)
            .ok_or(Error::Unauthenticated)?;
        let mut writes = self.writes.lock().await;
        writes.last_task_id += 1;
        let row = TaskRow {
            id: writes.last_task_id,
            owner_id,
            title: task.title,
            section_id: task.section_id,
            due_at: task.due_at,
            status: Some(task.status),
            assigned_at: None,
            linked_assignment_id: None,
        };
        writes.tasks.insert(row.id, row.clone());
        Ok(row)
    }

    async fn update_task(&self, id: i64, patch: TaskPatch) -> Result<TaskRow> {
        let mut writes = self.writes.lock().await;
        let row = writes.tasks.get_mut(&id).ok_or(Error::NotFound)?;
        patch.apply(row);
        Ok(row.clone())
    }

    async fn delete_task(&self, id: i64) -> Result<()> {
        self.writes
            .lock()
            .await
            .tasks
            .remove(&id)
            .ok_or(Error::NotFound)?;
        Ok(())
    }

    async fn student_assignments(&self) -> Result<(Vec<AssignmentDetail>, Vec<StudentDetail>)> {
        let mut data = self.classroom().await?;
        let writes = self.writes.lock().await;
        for row in &mut data.student_details {
            if let Some(status) = writes
                .progress
                .get(&(row.assignment_index_id, row.student_user_id))
            {
                row.assignment_grade
                    .get_or_insert_with(Default::default)
                    .assignment_status_type = Some(*status);
            }
        }
        Ok((data.assignments, data.student_details))
    }

    async fn update_student_progress(
        &self,
        assignment: i64,
        student: i64,
        status: i64,
    ) -> Result<()> {
        if self
            .context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            != Some(student)
        {
            return Err(Error::PermissionDenied);
        }
        let data = self
            .classroom
            .as_ref()
            .ok_or_else(|| Error::Unsupported("Classroom data unavailable".into()))?;
        let row = data
            .student_details
            .iter()
            .find(|row| row.assignment_index_id == assignment && row.student_user_id == student)
            .ok_or(Error::NotFound)?;
        if status == 1
            && data.assignments.iter().any(|item| {
                item.assignment_index_id == assignment && item.dropbox_ind == Some(true)
            })
            && !row.submission_results.iter().any(|result| {
                result
                    .last_submit_date
                    .as_ref()
                    .is_some_and(|date| !date.trim().is_empty())
            })
        {
            return Err(Error::FailedPrecondition);
        }
        self.writes
            .lock()
            .await
            .progress
            .insert((assignment, student), status);
        Ok(())
    }

    fn fixture(&self) -> bool {
        true
    }

    fn fixture_domains(&self) -> Option<FixtureDomains> {
        Some(FixtureDomains {
            academic: self.academic.is_some(),
            terms: self
                .academic
                .as_ref()
                .is_some_and(|data| data.marking_periods.is_some()),
            classroom: self.classroom.is_some(),
            grades: self.grades.is_some(),
            files: self.files.is_some(),
        })
    }
}
