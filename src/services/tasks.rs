use chrono::{DateTime, Datelike, Utc};
use lmspec::{
    classroom::v1::ProgressStatus,
    common::v1::{ResourceKind as Kind, ResourceRef},
    tasks::v1::{task_service_server::TaskService, *},
};
use tonic::{Request, Response, Status};

use super::{list_page, matches_enum, matches_ref, reference, required, validate, validate_enums};
use crate::{
    adapter::Adapter,
    blackbaud::tasks::{NewTask, TaskPatch, TaskRow},
    mapping::time::timestamp,
};

#[derive(Clone)]
pub struct TaskRpc {
    adapter: Adapter,
}

impl TaskRpc {
    pub fn new(adapter: Adapter) -> Self {
        Self { adapter }
    }

    fn map(&self, row: TaskRow) -> PersonalTask {
        let identity = &self.adapter.identity;
        PersonalTask {
            metadata: Some(identity.metadata(Kind::PersonalTask, row.id)),
            owner: Some(identity.reference(Kind::User, row.owner_id)),
            title: row.title,
            section: row
                .section_id
                .map(|id| identity.reference(Kind::Section, id)),
            due_at: timestamp(row.due_at.as_deref(), self.adapter.config.timezone),
            progress: match row.status {
                Some(-1) => ProgressStatus::NotStarted,
                Some(0) => ProgressStatus::InProgress,
                Some(1) => ProgressStatus::Completed,
                _ => ProgressStatus::Unspecified,
            } as i32,
            ..Default::default()
        }
    }

    async fn check_owner(&self, owner: Option<&ResourceRef>) -> Result<(), Status> {
        validate(&self.adapter, owner, Kind::User)?;
        if let Some(owner) = owner
            && self.adapter.current_user_ref().await? != *owner
        {
            return Err(Status::permission_denied(
                "Personal task owner differs from the caller",
            ));
        }
        Ok(())
    }

    fn id(&self, reference: Option<&ResourceRef>) -> Result<i64, Status> {
        required(&self.adapter, reference, Kind::PersonalTask)?;
        reference
            .and_then(|r| r.resource_id.parse().ok())
            .filter(|id| *id > 0)
            .ok_or_else(|| Status::invalid_argument("Invalid personal task identifier"))
    }

    async fn section(&self, reference: Option<&ResourceRef>) -> Result<Option<i64>, Status> {
        validate(&self.adapter, reference, Kind::Section)?;
        let Some(reference) = reference else {
            return Ok(None);
        };
        let id = reference
            .resource_id
            .parse::<i64>()
            .ok()
            .filter(|id| *id > 0)
            .ok_or_else(|| Status::invalid_argument("Invalid section identifier"))?;
        if !self
            .adapter
            .context()
            .await?
            .groups
            .iter()
            .any(|group| group.section_id.or(group.lead_section_id) == Some(id))
        {
            return Err(Status::not_found("Section not found"));
        }
        Ok(Some(id))
    }
}

pub(super) fn progress_code(progress: i32) -> Result<i64, Status> {
    match ProgressStatus::try_from(progress) {
        Ok(ProgressStatus::NotStarted) => Ok(-1),
        Ok(ProgressStatus::InProgress) => Ok(0),
        Ok(ProgressStatus::Completed) => Ok(1),
        _ => Err(Status::invalid_argument(
            "A defined progress status is required",
        )),
    }
}

pub(super) fn write_controls(
    expected_etag: Option<&str>,
    request_id: Option<&str>,
) -> Result<(), Status> {
    if expected_etag.is_some() || request_id.is_some() {
        return Err(Status::unimplemented(
            "ETags and request IDs are unavailable for this write",
        ));
    }
    Ok(())
}

fn title(value: &str) -> Result<String, Status> {
    let value = value.trim();
    if value.is_empty() || value.chars().count() > 255 {
        return Err(Status::invalid_argument(
            "Task title must contain 1–255 characters",
        ));
    }
    Ok(value.to_owned())
}

fn due_at(value: Option<&prost_types::Timestamp>) -> Result<Option<String>, Status> {
    value
        .map(|value| {
            let nanos = u32::try_from(value.nanos)
                .ok()
                .filter(|n| *n < 1_000_000_000)
                .ok_or_else(|| Status::invalid_argument("Invalid task deadline"))?;
            let instant: DateTime<Utc> = DateTime::from_timestamp(value.seconds, nanos)
                .filter(|t| (1..=9999).contains(&t.year()))
                .ok_or_else(|| Status::invalid_argument("Invalid task deadline"))?;
            Ok(instant.to_rfc3339())
        })
        .transpose()
}

#[tonic::async_trait]
impl TaskService for TaskRpc {
    async fn get_personal_task(
        &self,
        request: Request<GetPersonalTaskRequest>,
    ) -> Result<Response<GetPersonalTaskResponse>, Status> {
        let id = self.id(request.into_inner().r#ref.as_ref())?;
        let row = self
            .adapter
            .upstream
            .personal_tasks()
            .await?
            .into_iter()
            .find(|row| row.id == id)
            .ok_or_else(|| Status::not_found("Personal task not found"))?;
        Ok(Response::new(GetPersonalTaskResponse {
            personal_task: Some(self.map(row)),
        }))
    }

    async fn list_personal_tasks(
        &self,
        request: Request<ListPersonalTasksRequest>,
    ) -> Result<Response<ListPersonalTasksResponse>, Status> {
        let mut query = request.into_inner();
        self.check_owner(query.owner.as_ref()).await?;
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        validate_enums::<ProgressStatus>(&query.progress_statuses)?;
        if !query.priorities.is_empty() {
            return Err(Status::invalid_argument("Priority filter unsupported"));
        }
        let items: Vec<_> = self
            .adapter
            .upstream
            .personal_tasks()
            .await?
            .into_iter()
            .map(|row| self.map(row))
            .filter(|item| {
                matches_ref(query.section.as_ref(), item.section.as_ref())
                    && matches_enum(&query.progress_statuses, item.progress)
            })
            .collect();
        let (personal_tasks, page) = list_page!(&self.adapter, "ListPersonalTasks", query, items);
        Ok(Response::new(ListPersonalTasksResponse {
            personal_tasks,
            page: Some(page),
        }))
    }

    async fn create_personal_task(
        &self,
        request: Request<CreatePersonalTaskRequest>,
    ) -> Result<Response<CreatePersonalTaskResponse>, Status> {
        let request = request.into_inner();
        write_controls(None, request.request_id.as_deref())?;
        let task = request
            .personal_task
            .ok_or_else(|| Status::invalid_argument("Missing personal task"))?;
        self.check_owner(task.owner.as_ref()).await?;
        if task.metadata.is_some() || task.completed_at.is_some() {
            return Err(Status::invalid_argument(
                "Identity and completion time are provider-assigned",
            ));
        }
        if task.content.is_some() || task.priority.is_some() {
            return Err(Status::unimplemented(
                "Task content and priority writes are unavailable",
            ));
        }
        let row = self
            .adapter
            .upstream
            .create_task(NewTask {
                title: title(&task.title)?,
                section_id: self.section(task.section.as_ref()).await?,
                due_at: due_at(task.due_at.as_ref())?,
                status: if task.progress == 0 {
                    -1
                } else {
                    progress_code(task.progress)?
                },
            })
            .await?;
        Ok(Response::new(CreatePersonalTaskResponse {
            personal_task: Some(self.map(row)),
        }))
    }

    async fn update_personal_task(
        &self,
        request: Request<UpdatePersonalTaskRequest>,
    ) -> Result<Response<UpdatePersonalTaskResponse>, Status> {
        let request = request.into_inner();
        write_controls(
            request.expected_etag.as_deref(),
            request.request_id.as_deref(),
        )?;
        let task = request
            .personal_task
            .ok_or_else(|| Status::invalid_argument("Missing personal task"))?;
        let id = self.id(reference(&task.metadata))?;
        self.check_owner(task.owner.as_ref()).await?;
        let mask = request
            .update_mask
            .filter(|mask| !mask.paths.is_empty())
            .ok_or_else(|| Status::invalid_argument("A nonempty update mask is required"))?;
        let mut patch = TaskPatch::default();
        for field in mask.paths {
            match field.as_str() {
                "title" => patch.title = Some(title(&task.title)?),
                "section" => patch.section_id = Some(self.section(task.section.as_ref()).await?),
                "due_at" => patch.due_at = Some(due_at(task.due_at.as_ref())?),
                "progress" => patch.status = Some(progress_code(task.progress)?),
                "content" | "priority" => {
                    return Err(Status::unimplemented(
                        "Task content and priority writes are unavailable",
                    ));
                }
                _ => {
                    return Err(Status::invalid_argument(
                        "Unknown or immutable task field in update mask",
                    ));
                }
            }
        }
        let row = self.adapter.upstream.update_task(id, patch).await?;
        Ok(Response::new(UpdatePersonalTaskResponse {
            personal_task: Some(self.map(row)),
        }))
    }

    async fn delete_personal_task(
        &self,
        request: Request<DeletePersonalTaskRequest>,
    ) -> Result<Response<DeletePersonalTaskResponse>, Status> {
        let request = request.into_inner();
        write_controls(
            request.expected_etag.as_deref(),
            request.request_id.as_deref(),
        )?;
        self.adapter
            .upstream
            .delete_task(self.id(request.r#ref.as_ref())?)
            .await?;
        Ok(Response::new(DeletePersonalTaskResponse {}))
    }
}
