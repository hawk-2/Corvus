use serde::Deserialize;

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

#[derive(Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct FixtureUpstream {
    #[serde(flatten)]
    context: Context,
    academic: Option<AcademicData>,
    classroom: Option<ClassroomData>,
    grades: Option<Vec<GradeRow>>,
    files: Option<Vec<FileRow>>,
}

impl FixtureUpstream {
    pub fn new(context: Context) -> Self {
        Self {
            context,
            academic: None,
            classroom: None,
            grades: None,
            files: None,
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
