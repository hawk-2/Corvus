use std::collections::HashSet;

use lmspec::{
    academic::v1::{academic_service_server::AcademicService, *},
    common::v1::{ResourceKind, ResourceRef},
};

use tonic::{Request, Response, Status};

use crate::{
    adapter::Adapter, blackbaud::models::Group, mapping::academic, pagination::complete_page,
};

#[derive(Clone)]
pub struct AcademicRpc {
    adapter: Adapter,
}

impl AcademicRpc {
    pub fn new(adapter: Adapter) -> Self {
        Self { adapter }
    }

    async fn groups(&self) -> Result<Vec<Group>, Status> {
        let context = self.adapter.context().await?;

        let mut seen = HashSet::new();

        Ok(context
            .groups
            .into_iter()
            .filter(|group| {
                group.lead_section_id.is_some()
                    && !group.group_name.trim().is_empty()
                    && !matches!(
                        group.category.as_deref(),
                        Some(
                            "External Program"
                                | "Academic Department Groups"
                                | "School Wide"
                                | "Faculty & Staff"
                                | ""
                        )
                    )
            })
            .filter(|group| seen.insert(group.section_id.or(group.lead_section_id)))
            .collect())
    }

    async fn courses(&self) -> Result<Vec<Course>, Status> {
        let mut seen = HashSet::new();
        let mut courses = Vec::new();

        for group in self.groups().await? {
            if seen.insert(group.lead_section_id) {
                courses.push(academic::course(&self.adapter.identity, &group)?);
            }
        }

        Ok(courses)
    }

    async fn sections(&self) -> Result<Vec<Section>, Status> {
        self.groups()
            .await?
            .iter()
            .map(|group| academic::section(&self.adapter.identity, group).map_err(Status::from))
            .collect()
    }

    fn validate_ref(
        &self,
        reference: Option<ResourceRef>,
        kind: ResourceKind,
    ) -> Result<String, Status> {
        let reference =
            reference.ok_or_else(|| Status::invalid_argument("Missing resource reference"))?;

        Ok(self.adapter.identity.validate(&reference, kind)?.to_owned())
    }
}

#[tonic::async_trait]
impl AcademicService for AcademicRpc {
    async fn get_course(
        &self,
        request: Request<GetCourseRequest>,
    ) -> Result<Response<GetCourseResponse>, Status> {
        let id = self.validate_ref(request.into_inner().r#ref, ResourceKind::Course)?;

        let course = self
            .courses()
            .await?
            .into_iter()
            .find(|course| {
                course
                    .metadata
                    .as_ref()
                    .and_then(|m| m.r#ref.as_ref())
                    .is_some_and(|r| r.resource_id == id)
            })
            .ok_or_else(|| Status::not_found("Course not found"))?;

        Ok(Response::new(GetCourseResponse {
            course: Some(course),
        }))
    }

    async fn list_courses(
        &self,
        request: Request<ListCoursesRequest>,
    ) -> Result<Response<ListCoursesResponse>, Status> {
        let request = request.into_inner();

        if request.organization.is_some() {
            return Err(Status::invalid_argument("Organization filter unsupported"));
        }

        let (courses, page) = complete_page(self.courses().await?, request.page)?;

        Ok(Response::new(ListCoursesResponse {
            courses,
            page: Some(page),
        }))
    }

    async fn get_section(
        &self,
        request: Request<GetSectionRequest>,
    ) -> Result<Response<GetSectionResponse>, Status> {
        let id = self.validate_ref(request.into_inner().r#ref, ResourceKind::Section)?;

        let section = self
            .sections()
            .await?
            .into_iter()
            .find(|section| {
                section
                    .metadata
                    .as_ref()
                    .and_then(|m| m.r#ref.as_ref())
                    .is_some_and(|r| r.resource_id == id)
            })
            .ok_or_else(|| Status::not_found("Section not found"))?;

        Ok(Response::new(GetSectionResponse {
            section: Some(section),
        }))
    }

    async fn list_sections(
        &self,
        request: Request<ListSectionsRequest>,
    ) -> Result<Response<ListSectionsResponse>, Status> {
        let request = request.into_inner();

        if request.term.is_some() || request.organization.is_some() || request.archived.is_some() {
            return Err(Status::invalid_argument("Requested filter unsupported"));
        }

        let mut sections = self.sections().await?;

        if let Some(course) = request.course {
            self.adapter
                .identity
                .validate(&course, ResourceKind::Course)?;

            sections.retain(|section| section.course.as_ref() == Some(&course));
        }

        let (sections, page) = complete_page(sections, request.page)?;

        Ok(Response::new(ListSectionsResponse {
            sections,
            page: Some(page),
        }))
    }

    async fn get_current_user(
        &self,
        _: Request<GetCurrentUserRequest>,
    ) -> Result<Response<GetCurrentUserResponse>, Status> {
        Err(Status::unimplemented("GetCurrentUser"))
    }

    async fn get_organization(
        &self,
        _: Request<GetOrganizationRequest>,
    ) -> Result<Response<GetOrganizationResponse>, Status> {
        Err(Status::unimplemented("GetOrganization"))
    }

    async fn list_organizations(
        &self,
        _: Request<ListOrganizationsRequest>,
    ) -> Result<Response<ListOrganizationsResponse>, Status> {
        Err(Status::unimplemented("ListOrganizations"))
    }

    async fn get_user(
        &self,
        _: Request<GetUserRequest>,
    ) -> Result<Response<GetUserResponse>, Status> {
        Err(Status::unimplemented("GetUser"))
    }

    async fn get_term(
        &self,
        _: Request<GetTermRequest>,
    ) -> Result<Response<GetTermResponse>, Status> {
        Err(Status::unimplemented("GetTerm"))
    }

    async fn list_terms(
        &self,
        _: Request<ListTermsRequest>,
    ) -> Result<Response<ListTermsResponse>, Status> {
        Err(Status::unimplemented("ListTerms"))
    }

    async fn get_enrollment(
        &self,
        _: Request<GetEnrollmentRequest>,
    ) -> Result<Response<GetEnrollmentResponse>, Status> {
        Err(Status::unimplemented("GetEnrollment"))
    }

    async fn list_enrollments(
        &self,
        _: Request<ListEnrollmentsRequest>,
    ) -> Result<Response<ListEnrollmentsResponse>, Status> {
        Err(Status::unimplemented("ListEnrollments"))
    }
}
