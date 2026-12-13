use super::{
    list_page, matches_enum, matches_ref, reference, required, unsupported, validate,
    validate_enums,
};
use crate::{adapter::Adapter, mapping::assessment};
use lmspec::{
    assessment::v1::{assessment_service_server::AssessmentService, *},
    common::v1::ResourceKind as Kind,
};
use tonic::{Request, Response, Status};

#[derive(Clone)]
pub struct AssessmentRpc {
    adapter: Adapter,
}

impl AssessmentRpc {
    pub fn new(adapter: Adapter) -> Self {
        Self { adapter }
    }

    async fn grades(&self, section: Option<&str>) -> Result<Vec<Grade>, Status> {
        Ok(self
            .adapter
            .upstream
            .section_grades(section)
            .await?
            .iter()
            .filter_map(|row| assessment::grade(&self.adapter.identity, row))
            .collect())
    }
}

#[tonic::async_trait]
impl AssessmentService for AssessmentRpc {
    async fn get_grade(
        &self,
        request: Request<GetGradeRequest>,
    ) -> Result<Response<GetGradeResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::Grade)?;
        let grade = self
            .grades(None)
            .await?
            .into_iter()
            .find(|item| reference(&item.metadata) == request.r#ref.as_ref())
            .ok_or_else(|| Status::not_found("Resource not found"))?;
        Ok(Response::new(GetGradeResponse { grade: Some(grade) }))
    }

    async fn list_grades(
        &self,
        request: Request<ListGradesRequest>,
    ) -> Result<Response<ListGradesResponse>, Status> {
        let mut query = request.into_inner();
        if query.term.is_some() {
            return Err(Status::invalid_argument("term filter unsupported"));
        }
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        validate(&self.adapter, query.assignment.as_ref(), Kind::Assignment)?;
        validate(&self.adapter, query.student.as_ref(), Kind::User)?;
        validate_enums::<GradeStatus>(&query.statuses)?;
        let mut items = self
            .grades(query.section.as_ref().map(|r| r.resource_id.as_str()))
            .await?;
        items.retain(|item| {
            matches_ref(query.section.as_ref(), item.section.as_ref())
                && matches_ref(query.assignment.as_ref(), item.assignment.as_ref())
                && matches_ref(query.student.as_ref(), item.student.as_ref())
                && matches_enum(&query.statuses, item.status)
        });
        let (grades, page) = list_page!(&self.adapter, "ListGrades", query, items);
        Ok(Response::new(ListGradesResponse {
            grades,
            page: Some(page),
        }))
    }

    async fn create_grade(
        &self,
        _: Request<CreateGradeRequest>,
    ) -> Result<Response<CreateGradeResponse>, Status> {
        unsupported!("CreateGrade")
    }

    async fn update_grade(
        &self,
        _: Request<UpdateGradeRequest>,
    ) -> Result<Response<UpdateGradeResponse>, Status> {
        unsupported!("UpdateGrade")
    }

    async fn publish_grade(
        &self,
        _: Request<PublishGradeRequest>,
    ) -> Result<Response<PublishGradeResponse>, Status> {
        unsupported!("PublishGrade")
    }

    async fn get_rubric(
        &self,
        _: Request<GetRubricRequest>,
    ) -> Result<Response<GetRubricResponse>, Status> {
        unsupported!("GetRubric")
    }

    async fn list_rubrics(
        &self,
        _: Request<ListRubricsRequest>,
    ) -> Result<Response<ListRubricsResponse>, Status> {
        unsupported!("ListRubrics")
    }
}
