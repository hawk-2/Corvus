use super::*;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct Person {
    #[serde(deserialize_with = "required_id")]
    pub user_id: i64,
    pub name: String,
    pub given_name: Option<String>,
    pub family_name: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct RosterMember {
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    #[serde(deserialize_with = "required_id")]
    pub user_id: i64,
    pub teacher_type: Option<String>,
    pub enrollment_type: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SectionInfo {
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    pub identifier: Option<String>,
    pub room: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct AcademicData {
    pub marking_periods: Option<Vec<MarkingPeriod>>,
    #[serde(default)]
    pub people: Vec<Person>,
    #[serde(default)]
    pub roster: Vec<RosterMember>,
    #[serde(default)]
    pub section_info: Vec<SectionInfo>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct GradeRow {
    #[serde(deserialize_with = "required_id")]
    pub assignment_index_id: i64,
    #[serde(deserialize_with = "required_id")]
    pub student_id: i64,
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    #[serde(default, deserialize_with = "optional_number")]
    pub points: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub max_points: Option<f64>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub exempt: Option<bool>,
    pub comment: Option<String>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub include_cumulative_grade: Option<bool>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct FileRow {
    #[serde(deserialize_with = "required_id")]
    pub download_id: i64,
    pub friendly_file_name: String,
    pub media_type: Option<String>,
    pub size_bytes: Option<u64>,
    pub fixture_text: Option<String>,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct MarkingPeriod {
    #[serde(deserialize_with = "required_id")]
    pub marking_period_id: i64,
    #[serde(deserialize_with = "required_id")]
    pub section_id: i64,
    pub marking_period_description: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct GradebookPeriod {
    #[serde(deserialize_with = "required_id")]
    pub marking_period_id: i64,
    pub marking_period_description: Option<String>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct GradebookAssignment {
    #[serde(deserialize_with = "required_id")]
    pub assignment_index_id: i64,
    #[serde(default, deserialize_with = "optional_number")]
    pub points: Option<f64>,
    #[serde(default, deserialize_with = "optional_number")]
    pub max_points: Option<f64>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub exempt: Option<bool>,
    pub comment: Option<String>,
    #[serde(default, deserialize_with = "provider_flag")]
    pub include_cumulative_grade: Option<bool>,
}

impl GradebookAssignment {
    pub fn with_context(self, student_id: i64, section_id: i64) -> GradeRow {
        GradeRow {
            assignment_index_id: self.assignment_index_id,
            student_id,
            section_id,
            points: self.points,
            max_points: self.max_points,
            exempt: self.exempt,
            comment: self.comment,
            include_cumulative_grade: self.include_cumulative_grade,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "PascalCase")]
pub struct SchoolSectionInfo {
    pub identifier: Option<String>,
    pub room: Option<String>,
}
