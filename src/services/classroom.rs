use super::{
    list_page, matches_enum, matches_ref, reference, required, unsupported, validate,
    validate_enums,
};
use crate::{adapter::Adapter, mapping::classroom};
use lmspec::{
    classroom::v1::{classroom_service_server::ClassroomService, *},
    common::v1::ResourceKind as Kind,
};
use tonic::{Request, Response, Status};

#[derive(Clone)]
pub struct ClassroomRpc {
    adapter: Adapter,
}

impl ClassroomRpc {
    pub fn new(adapter: Adapter) -> Self {
        Self { adapter }
    }

    async fn assignments(&self) -> Result<Vec<Assignment>, Status> {
        self.adapter
            .upstream
            .assignments()
            .await?
            .into_iter()
            .map(|row| {
                classroom::assignment(&self.adapter.identity, row, self.adapter.config.timezone)
                    .map_err(Status::from)
            })
            .collect()
    }

    async fn student_assignments(
        &self,
    ) -> Result<Vec<(StudentAssignment, lmspec::common::v1::ResourceRef)>, Status> {
        let (assignments, student_details) = self.adapter.upstream.student_assignments().await?;
        let grades = match self.adapter.upstream.grades().await {
            Ok(rows) => rows,
            Err(crate::error::Error::Unsupported(_)) => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        let grade_ids: std::collections::HashSet<_> = grades
            .iter()
            .filter(|row| crate::mapping::assessment::grade(&self.adapter.identity, row).is_some())
            .map(|row| (row.assignment_index_id, row.student_id))
            .collect();
        let assignments: std::collections::HashMap<_, _> = assignments
            .iter()
            .map(|row| (row.assignment_index_id, row))
            .collect();
        student_details
            .iter()
            .map(|row| {
                let assignment = assignments.get(&row.assignment_index_id).ok_or_else(|| {
                    Status::data_loss("Student assignment references an absent assignment")
                })?;
                let item = classroom::student_assignment(
                    &self.adapter.identity,
                    row,
                    assignment.due_date.as_deref(),
                    grade_ids.contains(&(row.assignment_index_id, row.student_user_id)),
                    self.adapter.config.timezone,
                );
                Ok((
                    item,
                    self.adapter
                        .identity
                        .reference(Kind::Section, assignment.section_id),
                ))
            })
            .collect()
    }

    async fn submissions(&self) -> Result<Vec<Submission>, Status> {
        let data = self.adapter.upstream.classroom().await?;
        Ok(data
            .student_details
            .iter()
            .flat_map(|row| {
                row.submission_results.iter().map(|result| {
                    classroom::submission(
                        &self.adapter.identity,
                        row,
                        result,
                        self.adapter.config.timezone,
                    )
                })
            })
            .collect())
    }

    async fn topics(&self) -> Result<Vec<Topic>, Status> {
        self.adapter
            .upstream
            .topics()
            .await?
            .into_iter()
            .map(|row| classroom::topic(&self.adapter.identity, row).map_err(Status::from))
            .collect()
    }

    async fn materials(&self) -> Result<Vec<Material>, Status> {
        let items = self.adapter.upstream.topic_items().await?;
        let files = if items.iter().any(|item| item.download_id.is_some()) {
            self.adapter.upstream.files().await?
        } else {
            Vec::new()
        };
        items
            .into_iter()
            .map(|row| {
                let file = row
                    .download_id
                    .map(|id| {
                        files
                            .iter()
                            .find(|file| file.download_id == id)
                            .ok_or_else(|| Status::data_loss("Material references an absent file"))
                    })
                    .transpose()?;
                Ok(classroom::material(&self.adapter.identity, row, file))
            })
            .collect()
    }

    async fn announcements(&self) -> Result<Vec<Announcement>, Status> {
        Ok(self
            .adapter
            .upstream
            .announcements()
            .await?
            .into_iter()
            .map(|row| {
                classroom::announcement(&self.adapter.identity, row, self.adapter.config.timezone)
            })
            .collect())
    }
}

#[tonic::async_trait]
impl ClassroomService for ClassroomRpc {
    async fn get_assignment(
        &self,
        request: Request<GetAssignmentRequest>,
    ) -> Result<Response<GetAssignmentResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::Assignment)?;
        let id = request
            .r#ref
            .as_ref()
            .ok_or_else(|| Status::invalid_argument("Missing assignment reference"))?;
        let row = self.adapter.upstream.assignment(&id.resource_id).await?;
        let assignment =
            classroom::assignment(&self.adapter.identity, row, self.adapter.config.timezone)?;
        Ok(Response::new(GetAssignmentResponse {
            assignment: Some(assignment),
        }))
    }

    async fn list_assignments(
        &self,
        request: Request<ListAssignmentsRequest>,
    ) -> Result<Response<ListAssignmentsResponse>, Status> {
        let mut query = request.into_inner();
        if query.topic.is_some() {
            return Err(Status::invalid_argument("topic filter unsupported"));
        }
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        validate_enums::<AssignmentKind>(&query.kinds)?;
        if !query.publication_statuses.is_empty() {
            return Err(Status::invalid_argument(
                "publication_statuses filter unsupported",
            ));
        }
        let mut items = self.assignments().await?;
        items.retain(|item| {
            matches_ref(query.section.as_ref(), item.section.as_ref())
                && matches_enum(&query.kinds, item.kind)
        });
        let (assignments, page) = list_page!(&self.adapter, "ListAssignments", query, items);
        Ok(Response::new(ListAssignmentsResponse {
            assignments,
            page: Some(page),
        }))
    }

    async fn create_assignment(
        &self,
        _: Request<CreateAssignmentRequest>,
    ) -> Result<Response<CreateAssignmentResponse>, Status> {
        unsupported!("CreateAssignment")
    }

    async fn update_assignment(
        &self,
        _: Request<UpdateAssignmentRequest>,
    ) -> Result<Response<UpdateAssignmentResponse>, Status> {
        unsupported!("UpdateAssignment")
    }

    async fn delete_assignment(
        &self,
        _: Request<DeleteAssignmentRequest>,
    ) -> Result<Response<DeleteAssignmentResponse>, Status> {
        unsupported!("DeleteAssignment")
    }

    async fn publish_assignment(
        &self,
        _: Request<PublishAssignmentRequest>,
    ) -> Result<Response<PublishAssignmentResponse>, Status> {
        unsupported!("PublishAssignment")
    }

    async fn get_student_assignment(
        &self,
        request: Request<GetStudentAssignmentRequest>,
    ) -> Result<Response<GetStudentAssignmentResponse>, Status> {
        let query = request.into_inner();
        required(&self.adapter, query.assignment.as_ref(), Kind::Assignment)?;
        validate(&self.adapter, query.student.as_ref(), Kind::User)?;
        let student = match query.student {
            Some(student) => student,
            None => self.adapter.current_user_ref().await?,
        };
        let (student_assignment, _) = self
            .student_assignments()
            .await?
            .into_iter()
            .find(|(item, _)| {
                item.assignment == query.assignment && item.student.as_ref() == Some(&student)
            })
            .ok_or_else(|| Status::not_found("Student assignment not found"))?;
        Ok(Response::new(GetStudentAssignmentResponse {
            student_assignment: Some(student_assignment),
        }))
    }

    async fn list_student_assignments(
        &self,
        request: Request<ListStudentAssignmentsRequest>,
    ) -> Result<Response<ListStudentAssignmentsResponse>, Status> {
        let mut query = request.into_inner();
        validate(&self.adapter, query.student.as_ref(), Kind::User)?;
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        validate(&self.adapter, query.assignment.as_ref(), Kind::Assignment)?;
        validate_enums::<ProgressStatus>(&query.progress_statuses)?;
        let items = self
            .student_assignments()
            .await?
            .into_iter()
            .filter_map(|(item, section)| {
                (matches_ref(query.student.as_ref(), item.student.as_ref())
                    && matches_ref(query.section.as_ref(), Some(&section))
                    && matches_ref(query.assignment.as_ref(), item.assignment.as_ref())
                    && matches_enum(&query.progress_statuses, item.progress)
                    && (query.missing.is_none() || query.missing == item.missing)
                    && (query.exempt.is_none() || query.exempt == item.exempt))
                    .then_some(item)
            })
            .collect::<Vec<_>>();
        let (student_assignments, page) =
            list_page!(&self.adapter, "ListStudentAssignments", query, items);
        Ok(Response::new(ListStudentAssignmentsResponse {
            student_assignments,
            page: Some(page),
        }))
    }

    async fn update_student_progress(
        &self,
        request: Request<UpdateStudentProgressRequest>,
    ) -> Result<Response<UpdateStudentProgressResponse>, Status> {
        let request = request.into_inner();
        super::tasks::write_controls(
            request.expected_etag.as_deref(),
            request.request_id.as_deref(),
        )?;
        let code = super::tasks::progress_code(request.progress)?;
        required(
            &self.adapter,
            request.r#ref.as_ref(),
            Kind::StudentAssignment,
        )?;
        let reference = request
            .r#ref
            .as_ref()
            .ok_or_else(|| Status::invalid_argument("Missing reference"))?;
        let (assignment, student) = reference
            .resource_id
            .split_once(':')
            .and_then(|(assignment, student)| {
                Some((
                    assignment.parse::<i64>().ok()?,
                    student.parse::<i64>().ok()?,
                ))
            })
            .filter(|(assignment, student)| *assignment > 0 && *student > 0)
            .ok_or_else(|| Status::invalid_argument("Invalid student assignment identifier"))?;
        let current = self.adapter.current_user_ref().await?;
        if current.resource_id != student.to_string() {
            return Err(Status::permission_denied(
                "Student progress belongs to another user",
            ));
        }
        let (mut item, _) = self
            .student_assignments()
            .await?
            .into_iter()
            .find(|(item, _)| super::reference(&item.metadata) == Some(reference))
            .ok_or_else(|| Status::not_found("Student assignment not found"))?;
        self.adapter
            .upstream
            .update_student_progress(assignment, student, code)
            .await?;
        item.progress = request.progress;
        Ok(Response::new(UpdateStudentProgressResponse {
            student_assignment: Some(item),
        }))
    }

    async fn get_submission(
        &self,
        request: Request<GetSubmissionRequest>,
    ) -> Result<Response<GetSubmissionResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::Submission)?;
        let submission = self
            .submissions()
            .await?
            .into_iter()
            .find(|item| reference(&item.metadata) == request.r#ref.as_ref())
            .ok_or_else(|| Status::not_found("Resource not found"))?;
        Ok(Response::new(GetSubmissionResponse {
            submission: Some(submission),
        }))
    }

    async fn list_submissions(
        &self,
        request: Request<ListSubmissionsRequest>,
    ) -> Result<Response<ListSubmissionsResponse>, Status> {
        let mut query = request.into_inner();
        validate(&self.adapter, query.assignment.as_ref(), Kind::Assignment)?;
        validate(&self.adapter, query.author.as_ref(), Kind::User)?;
        validate_enums::<SubmissionStatus>(&query.statuses)?;
        let mut items = self.submissions().await?;
        items.retain(|item| {
            matches_ref(query.assignment.as_ref(), item.assignment.as_ref())
                && matches_ref(query.author.as_ref(), item.author.as_ref())
                && matches_enum(&query.statuses, item.status)
        });
        let (submissions, page) = list_page!(&self.adapter, "ListSubmissions", query, items);
        Ok(Response::new(ListSubmissionsResponse {
            submissions,
            page: Some(page),
        }))
    }

    async fn create_submission(
        &self,
        _: Request<CreateSubmissionRequest>,
    ) -> Result<Response<CreateSubmissionResponse>, Status> {
        unsupported!("CreateSubmission")
    }

    async fn update_submission(
        &self,
        _: Request<UpdateSubmissionRequest>,
    ) -> Result<Response<UpdateSubmissionResponse>, Status> {
        unsupported!("UpdateSubmission")
    }

    async fn submit_submission(
        &self,
        _: Request<SubmitSubmissionRequest>,
    ) -> Result<Response<SubmitSubmissionResponse>, Status> {
        unsupported!("SubmitSubmission")
    }

    async fn withdraw_submission(
        &self,
        _: Request<WithdrawSubmissionRequest>,
    ) -> Result<Response<WithdrawSubmissionResponse>, Status> {
        unsupported!("WithdrawSubmission")
    }

    async fn list_topics(
        &self,
        request: Request<ListTopicsRequest>,
    ) -> Result<Response<ListTopicsResponse>, Status> {
        let mut query = request.into_inner();
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        if self.adapter.upstream.school_web() && query.parent.is_some() {
            return Err(Status::invalid_argument(
                "Parent filter unavailable for live topics",
            ));
        }
        validate(&self.adapter, query.parent.as_ref(), Kind::Topic)?;
        let mut items = self.topics().await?;
        items.retain(|item| {
            matches_ref(query.section.as_ref(), item.section.as_ref())
                && matches_ref(query.parent.as_ref(), item.parent.as_ref())
        });
        let (topics, page) = list_page!(&self.adapter, "ListTopics", query, items);
        Ok(Response::new(ListTopicsResponse {
            topics,
            page: Some(page),
        }))
    }

    async fn list_materials(
        &self,
        request: Request<ListMaterialsRequest>,
    ) -> Result<Response<ListMaterialsResponse>, Status> {
        let mut query = request.into_inner();
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        validate(&self.adapter, query.topic.as_ref(), Kind::Topic)?;
        validate_enums::<MaterialKind>(&query.kinds)?;
        let mut items = self.materials().await?;
        items.retain(|item| {
            matches_ref(query.section.as_ref(), item.section.as_ref())
                && matches_ref(query.topic.as_ref(), item.topic.as_ref())
                && matches_enum(&query.kinds, item.kind)
        });
        let (materials, page) = list_page!(&self.adapter, "ListMaterials", query, items);
        Ok(Response::new(ListMaterialsResponse {
            materials,
            page: Some(page),
        }))
    }

    async fn list_announcements(
        &self,
        request: Request<ListAnnouncementsRequest>,
    ) -> Result<Response<ListAnnouncementsResponse>, Status> {
        let mut query = request.into_inner();
        if query.organization.is_some() {
            return Err(Status::invalid_argument("organization filter unsupported"));
        }
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        let mut items = self.announcements().await?;
        items.retain(|item| matches_ref(query.section.as_ref(), item.section.as_ref()));
        let (announcements, page) = list_page!(&self.adapter, "ListAnnouncements", query, items);
        Ok(Response::new(ListAnnouncementsResponse {
            announcements,
            page: Some(page),
        }))
    }

    async fn list_discussions(
        &self,
        _: Request<ListDiscussionsRequest>,
    ) -> Result<Response<ListDiscussionsResponse>, Status> {
        unsupported!("ListDiscussions")
    }

    async fn list_discussion_posts(
        &self,
        _: Request<ListDiscussionPostsRequest>,
    ) -> Result<Response<ListDiscussionPostsResponse>, Status> {
        unsupported!("ListDiscussionPosts")
    }

    async fn create_discussion_post(
        &self,
        _: Request<CreateDiscussionPostRequest>,
    ) -> Result<Response<CreateDiscussionPostResponse>, Status> {
        unsupported!("CreateDiscussionPost")
    }
}
