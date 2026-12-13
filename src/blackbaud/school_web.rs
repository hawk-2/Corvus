use std::collections::BTreeSet;

use crate::{
    blackbaud::{
        client::BlackbaudClient,
        models::{
            Context,
            classroom::{
                AssignmentCenter, AssignmentDetail, AssignmentGrade, SectionAssignmentRow,
                StudentDetail,
            },
            extras::{GradeRow, GradebookAssignment, GradebookPeriod, MarkingPeriod},
        },
        session::Upstream,
    },
    error::{Error, Result},
};

/// Read-only school web routes for an externally authorized transport.
pub struct SchoolWebUpstream {
    client: BlackbaudClient,
}

impl SchoolWebUpstream {
    pub fn new(client: BlackbaudClient) -> Self {
        Self { client }
    }
}

#[tonic::async_trait]
impl Upstream for SchoolWebUpstream {
    fn school_web(&self) -> bool {
        true
    }

    async fn context(&self) -> Result<Context> {
        let context: Context = self.client.get("/api/webapp/context", &[]).await?;
        if !context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .is_some_and(|id| id > 0)
        {
            return Err(Error::Unauthenticated);
        }
        Ok(context)
    }

    async fn terms(&self) -> Result<Vec<MarkingPeriod>> {
        let context = self.context().await?;
        let mut terms = Vec::new();
        for section in Self::lead_sections(&context) {
            for period in self.marking_periods(section).await? {
                if let Some(name) = period
                    .marking_period_description
                    .filter(|name| !name.trim().is_empty())
                {
                    terms.push(MarkingPeriod {
                        marking_period_id: period.marking_period_id,
                        section_id: section,
                        marking_period_description: name,
                    });
                }
            }
        }
        Ok(terms)
    }

    async fn section_grades(&self, section_id: Option<&str>) -> Result<Vec<GradeRow>> {
        let context = self.context().await?;
        let student_id = context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .ok_or(Error::Unauthenticated)?;
        let student = student_id.to_string();
        let mut grades = Vec::new();
        let mut seen = BTreeSet::new();
        for section in Self::lead_sections(&context) {
            let section_param = section.to_string();
            if section_id.is_some_and(|id| id != section_param) {
                continue;
            }
            for period in self.marking_periods(section).await? {
                let rows: Vec<GradebookAssignment> = self
                    .client
                    .get(
                        "/api/gradebook/AssignmentPerformanceStudent",
                        &[
                            ("sectionId", &section_param),
                            ("markingPeriodId", &period.marking_period_id.to_string()),
                            ("studentId", &student),
                        ],
                    )
                    .await?;
                for row in rows {
                    if !seen.insert(row.assignment_index_id) {
                        return Err(Error::InvalidResponse(
                            "Duplicate gradebook assignment index".into(),
                        ));
                    }
                    grades.push(row.with_context(student_id, section));
                }
            }
        }
        Ok(grades)
    }

    async fn assignments(&self) -> Result<Vec<AssignmentDetail>> {
        self.section_assignments(self.context().await?).await
    }

    async fn student_assignments(&self) -> Result<(Vec<AssignmentDetail>, Vec<StudentDetail>)> {
        let context = self.context().await?;
        let student_user_id = context
            .user_info
            .as_ref()
            .and_then(|user| user.user_id)
            .ok_or(Error::Unauthenticated)?;
        let assignments = self.section_assignments(context).await?;
        let visible: BTreeSet<_> = assignments
            .iter()
            .map(|row| row.assignment_index_id)
            .collect();
        let center: AssignmentCenter = self
            .client
            .get(
                "/api/assignment2/StudentAssignmentCenterGet",
                &[("displayByDueDate", "true")],
            )
            .await?;
        let mut seen = BTreeSet::new();
        let mut students = Vec::new();
        for (bucket, rows) in center.buckets() {
            for row in rows {
                if row.user_task_ind == Some(true) {
                    continue;
                }
                let assignment_index_id =
                    row.assignment_index_id
                        .filter(|id| *id > 0)
                        .ok_or_else(|| {
                            Error::InvalidResponse("Missing assignment center index".into())
                        })?;
                if !visible.contains(&assignment_index_id) || !seen.insert(assignment_index_id) {
                    continue;
                }
                students.push(StudentDetail {
                    student_user_id,
                    assignment_index_id,
                    assignment_grade: Some(AssignmentGrade {
                        assignment_status_type: None,
                        late_ind: row.late_ind,
                        missing_ind: row.missing_ind,
                        exempt_ind: row.exempt_ind,
                        incomplete_ind: row.incomplete_ind,
                    }),
                    center_status: row.assignment_status_type,
                    center_bucket: Some(bucket.into()),
                    date_due: row.date_due,
                    submission_results: Vec::new(),
                });
            }
        }
        Ok((assignments, students))
    }
}

impl SchoolWebUpstream {
    async fn marking_periods(&self, section: i64) -> Result<Vec<GradebookPeriod>> {
        self.client
            .get(
                "/api/datadirect/GradeBookMarkingPeriodList",
                &[("sectionId", &section.to_string())],
            )
            .await
    }

    fn lead_sections(context: &Context) -> BTreeSet<i64> {
        context
            .groups
            .iter()
            .filter(|group| {
                !matches!(
                    group.category.as_deref().map(str::trim),
                    None | Some(
                        "" | "External Program"
                            | "Academic Department Groups"
                            | "School Wide"
                            | "Faculty & Staff"
                    )
                )
            })
            .filter_map(|group| group.lead_section_id.filter(|id| *id > 0))
            .collect()
    }

    async fn section_assignments(&self, context: Context) -> Result<Vec<AssignmentDetail>> {
        let sections = Self::lead_sections(&context);
        let mut assignments = Vec::new();
        let mut seen = BTreeSet::new();
        for section in sections {
            let rows: Vec<SectionAssignmentRow> = self
                .client
                .get(
                    &format!("/api/assignment/forsection/{section}/"),
                    &[("format", "json"), ("dateSort", "1"), ("personaId", "2")],
                )
                .await?;
            for row in rows {
                if !seen.insert(row.assignment_index_id) {
                    return Err(Error::InvalidResponse("Duplicate assignment index".into()));
                }
                assignments.push(row.into_detail(section));
            }
        }
        Ok(assignments)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{adapter::Adapter, config::Config, services::classroom::ClassroomRpc};
    use lmspec::classroom::v1::{
        ListAssignmentsRequest, classroom_service_server::ClassroomService,
    };
    use serde_json::json;
    use std::sync::Arc;
    use tonic::Request;
    use wiremock::{
        Mock, MockServer, ResponseTemplate,
        matchers::{method, path, query_param},
    };

    #[tokio::test]
    async fn lists_assignments_via_school_web_routes_and_maps_lmspec_refs() {
        let server = MockServer::start().await;
        Mock::given(method("GET")).and(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "UserInfo": {"UserId": 7},
                "Groups": [
                    {"GroupName": "Math", "SectionId": 101, "LeadSectionId": 101, "Category": "Mathematics"},
                    {"GroupName": "Math", "SectionId": 102, "LeadSectionId": 101, "Category": "Mathematics"},
                    {"GroupName": "School", "SectionId": 999, "LeadSectionId": 999, "Category": "School Wide"}
                ]
            }))).expect(2).mount(&server).await;
        Mock::given(method("GET")).and(path("/api/assignment/forsection/101/"))
            .and(query_param("format", "json")).and(query_param("dateSort", "1")).and(query_param("personaId", "2"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"AssignmentIndexId": "501", "AssignmentDescription": "Read chapter 3", "DateDue": "11/2/2026 9:00 AM", "Major": 0}
            ]))).expect(2).mount(&server).await;
        Mock::given(method("GET"))
            .and(path("/api/assignment2/StudentAssignmentCenterGet"))
            .and(query_param("displayByDueDate", "true"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "Missing": [{"AssignmentIndexId": 501, "AssignmentStatusType": 1, "MissingInd": 1}],
                "DueToday": [{"UserTaskInd": 1}],
                "DueTomorrow": [{"AssignmentIndexId": 501, "AssignmentStatusType": 0}]
            })))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        let config = Config::new(
            "school-web-test",
            "https://example.invalid",
            "America/New_York",
        )
        .unwrap();
        let rpc = ClassroomRpc::new(Adapter::new(config, Arc::new(upstream)).unwrap());
        let result = rpc
            .list_assignments(Request::new(ListAssignmentsRequest::default()))
            .await
            .unwrap()
            .into_inner();
        assert_eq!(result.assignments.len(), 1);
        let assignment = &result.assignments[0];
        assert_eq!(
            assignment
                .metadata
                .as_ref()
                .unwrap()
                .r#ref
                .as_ref()
                .unwrap()
                .resource_id,
            "501"
        );
        assert_eq!(assignment.section.as_ref().unwrap().resource_id, "101");
        assert!(assignment.due_at.is_some());
        assert_eq!(
            assignment.grading_policy.as_ref().unwrap().major,
            Some(false)
        );
        let states = rpc
            .list_student_assignments(Request::new(Default::default()))
            .await
            .unwrap()
            .into_inner()
            .student_assignments;
        assert_eq!(states.len(), 1);
        assert_eq!(
            states[0].assignment,
            assignment.metadata.as_ref().unwrap().r#ref
        );
        assert_eq!(states[0].missing, Some(true));
        assert_eq!(
            states[0].progress,
            lmspec::classroom::v1::ProgressStatus::Unspecified as i32
        );
        assert!(states[0].latest_submission.is_none());
        assert_eq!(server.received_requests().await.unwrap().len(), 5);
    }

    #[tokio::test]
    async fn gradebook_reads_the_context_student_and_preserves_provider_denial() {
        let server = MockServer::start().await;
        Mock::given(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "UserInfo": {"UserId": 7},
                "Groups": [
                    {"GroupName": "Math", "LeadSectionId": 101, "Category": "Mathematics"},
                    {"GroupName": "Science", "LeadSectionId": 102, "Category": "Science"}
                ]
            })))
            .expect(3)
            .mount(&server)
            .await;
        Mock::given(path("/api/datadirect/GradeBookMarkingPeriodList"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"MarkingPeriodId": 501, "MarkingPeriodDescription": "Term one"}
            ])))
            .expect(4)
            .mount(&server)
            .await;
        Mock::given(path("/api/gradebook/AssignmentPerformanceStudent"))
            .and(query_param("studentId", "7"))
            .and(query_param("sectionId", "101"))
            .and(query_param("markingPeriodId", "501"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!([
                {"AssignmentIndexId": 701, "Points": 0, "MaxPoints": 100}
            ])))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/api/gradebook/AssignmentPerformanceStudent"))
            .and(query_param("studentId", "7"))
            .and(query_param("sectionId", "102"))
            .and(query_param("markingPeriodId", "501"))
            .respond_with(ResponseTemplate::new(403))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        let terms = upstream.terms().await.unwrap();
        assert_eq!(terms.len(), 2);
        assert_eq!(terms[0].section_id, 101);
        let grades = upstream.section_grades(Some("101")).await.unwrap();
        assert_eq!(grades.len(), 1);
        assert_eq!(grades[0].student_id, 7);
        assert_eq!(grades[0].points, Some(0.0));
        assert!(matches!(
            upstream.section_grades(Some("102")).await,
            Err(Error::PermissionDenied)
        ));
    }

    #[tokio::test]
    async fn anonymous_context_cannot_enumerate_assignments() {
        let server = MockServer::start().await;
        Mock::given(path("/api/webapp/context"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({"UserInfo": {}})))
            .expect(1)
            .mount(&server)
            .await;
        let upstream =
            SchoolWebUpstream::new(BlackbaudClient::local_mock(server.uri().parse().unwrap()));
        assert!(matches!(
            upstream.assignments().await,
            Err(Error::Unauthenticated)
        ));
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }
}
