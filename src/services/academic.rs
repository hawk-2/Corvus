use super::{
    list_page, matches_enum, matches_ref, reference, required, unsupported, validate,
    validate_enums,
};
use crate::blackbaud::models::Group;
use crate::{adapter::Adapter, mapping::academic};
use lmspec::{
    academic::v1::{academic_service_server::AcademicService, *},
    common::v1::ResourceKind as Kind,
};
use std::collections::HashSet;
use tonic::{Request, Response, Status};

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
                group.lead_section_id.is_some_and(|id| id > 0)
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
        let details = match self.adapter.upstream.academic().await {
            Ok(data) => data.section_info,
            Err(crate::error::Error::Unsupported(_)) => Vec::new(),
            Err(error) => return Err(error.into()),
        };
        self.groups()
            .await?
            .iter()
            .map(|group| {
                let mut section = academic::section(&self.adapter.identity, group)?;
                if let Some(detail) = details.iter().find(|detail| {
                    Some(detail.section_id) == group.section_id.or(group.lead_section_id)
                }) {
                    section.code = detail.identifier.clone();
                    section.room = detail.room.clone();
                }
                Ok(section)
            })
            .collect()
    }

    async fn users(&self) -> Result<Vec<User>, Status> {
        Ok(self
            .adapter
            .upstream
            .academic()
            .await?
            .people
            .into_iter()
            .map(|row| academic::user(&self.adapter.identity, row))
            .collect())
    }

    async fn terms(&self) -> Result<Vec<AcademicTerm>, Status> {
        Ok(self
            .adapter
            .upstream
            .academic()
            .await?
            .marking_periods
            .ok_or_else(|| Status::unimplemented("Marking periods unavailable"))?
            .into_iter()
            .map(|row| academic::term(&self.adapter.identity, row))
            .collect())
    }

    async fn enrollments(&self) -> Result<Vec<Enrollment>, Status> {
        let mut enrollments = std::collections::BTreeMap::<String, Enrollment>::new();
        for item in self
            .adapter
            .upstream
            .academic()
            .await?
            .roster
            .into_iter()
            .filter_map(|row| academic::enrollment(&self.adapter.identity, row))
        {
            let key = reference(&item.metadata)
                .ok_or_else(|| Status::internal("Missing enrollment identity"))?
                .resource_id
                .clone();
            enrollments
                .entry(key)
                .and_modify(|entry| {
                    entry.roles.extend_from_slice(&item.roles);
                    entry.roles.sort_unstable();
                    entry.roles.dedup();
                })
                .or_insert(item);
        }
        Ok(enrollments.into_values().collect())
    }
}

#[tonic::async_trait]
impl AcademicService for AcademicRpc {
    async fn get_current_user(
        &self,
        request: Request<GetCurrentUserRequest>,
    ) -> Result<Response<GetCurrentUserResponse>, Status> {
        let _ = request.into_inner();
        let current = self.adapter.current_user_ref().await?;
        let user = match self.users().await {
            Ok(users) => users
                .into_iter()
                .find(|user| reference(&user.metadata) == Some(&current)),
            Err(error) if error.code() == tonic::Code::Unimplemented => None,
            Err(error) => return Err(error),
        }
        .unwrap_or_else(|| User {
            metadata: Some(
                self.adapter
                    .identity
                    .metadata(Kind::User, current.resource_id),
            ),
            ..Default::default()
        });
        Ok(Response::new(GetCurrentUserResponse { user: Some(user) }))
    }

    async fn get_organization(
        &self,
        _: Request<GetOrganizationRequest>,
    ) -> Result<Response<GetOrganizationResponse>, Status> {
        unsupported!("GetOrganization")
    }

    async fn list_organizations(
        &self,
        _: Request<ListOrganizationsRequest>,
    ) -> Result<Response<ListOrganizationsResponse>, Status> {
        unsupported!("ListOrganizations")
    }

    async fn get_user(
        &self,
        request: Request<GetUserRequest>,
    ) -> Result<Response<GetUserResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::User)?;
        let user = self
            .users()
            .await?
            .into_iter()
            .find(|item| reference(&item.metadata) == request.r#ref.as_ref())
            .ok_or_else(|| Status::not_found("Resource not found"))?;
        Ok(Response::new(GetUserResponse { user: Some(user) }))
    }

    async fn get_term(
        &self,
        request: Request<GetTermRequest>,
    ) -> Result<Response<GetTermResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::Term)?;
        let term = self
            .terms()
            .await?
            .into_iter()
            .find(|item| reference(&item.metadata) == request.r#ref.as_ref())
            .ok_or_else(|| Status::not_found("Term not found"))?;
        Ok(Response::new(GetTermResponse { term: Some(term) }))
    }

    async fn list_terms(
        &self,
        request: Request<ListTermsRequest>,
    ) -> Result<Response<ListTermsResponse>, Status> {
        let mut query = request.into_inner();
        if query.organization.is_some() || query.parent.is_some() {
            return Err(Status::invalid_argument(
                "Organization and parent filters unsupported",
            ));
        }
        validate_enums::<TermKind>(&query.kinds)?;
        let mut items = self.terms().await?;
        items.retain(|item| matches_enum(&query.kinds, item.kind));
        let (terms, page) = list_page!(&self.adapter, "ListTerms", query, items);
        Ok(Response::new(ListTermsResponse {
            terms,
            page: Some(page),
        }))
    }

    async fn get_course(
        &self,
        request: Request<GetCourseRequest>,
    ) -> Result<Response<GetCourseResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::Course)?;
        let course = self
            .courses()
            .await?
            .into_iter()
            .find(|item| reference(&item.metadata) == request.r#ref.as_ref())
            .ok_or_else(|| Status::not_found("Resource not found"))?;
        Ok(Response::new(GetCourseResponse {
            course: Some(course),
        }))
    }

    async fn list_courses(
        &self,
        request: Request<ListCoursesRequest>,
    ) -> Result<Response<ListCoursesResponse>, Status> {
        let mut query = request.into_inner();
        if query.organization.is_some() {
            return Err(Status::invalid_argument("organization filter unsupported"));
        }
        let items = self.courses().await?;
        let (courses, page) = list_page!(&self.adapter, "ListCourses", query, items);
        Ok(Response::new(ListCoursesResponse {
            courses,
            page: Some(page),
        }))
    }

    async fn get_section(
        &self,
        request: Request<GetSectionRequest>,
    ) -> Result<Response<GetSectionResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::Section)?;
        let section = self
            .sections()
            .await?
            .into_iter()
            .find(|item| reference(&item.metadata) == request.r#ref.as_ref())
            .ok_or_else(|| Status::not_found("Resource not found"))?;
        Ok(Response::new(GetSectionResponse {
            section: Some(section),
        }))
    }

    async fn list_sections(
        &self,
        request: Request<ListSectionsRequest>,
    ) -> Result<Response<ListSectionsResponse>, Status> {
        let mut query = request.into_inner();
        if query.term.is_some() {
            return Err(Status::invalid_argument("term filter unsupported"));
        }
        if query.organization.is_some() {
            return Err(Status::invalid_argument("organization filter unsupported"));
        }
        if query.archived.is_some() {
            return Err(Status::invalid_argument("archived filter unsupported"));
        }
        validate(&self.adapter, query.course.as_ref(), Kind::Course)?;
        let mut items = self.sections().await?;
        items.retain(|item| matches_ref(query.course.as_ref(), item.course.as_ref()));
        let (sections, page) = list_page!(&self.adapter, "ListSections", query, items);
        Ok(Response::new(ListSectionsResponse {
            sections,
            page: Some(page),
        }))
    }

    async fn get_enrollment(
        &self,
        request: Request<GetEnrollmentRequest>,
    ) -> Result<Response<GetEnrollmentResponse>, Status> {
        let request = request.into_inner();
        required(&self.adapter, request.r#ref.as_ref(), Kind::Enrollment)?;
        let enrollment = self
            .enrollments()
            .await?
            .into_iter()
            .find(|item| reference(&item.metadata) == request.r#ref.as_ref())
            .ok_or_else(|| Status::not_found("Resource not found"))?;
        Ok(Response::new(GetEnrollmentResponse {
            enrollment: Some(enrollment),
        }))
    }

    async fn list_enrollments(
        &self,
        request: Request<ListEnrollmentsRequest>,
    ) -> Result<Response<ListEnrollmentsResponse>, Status> {
        let mut query = request.into_inner();
        validate(&self.adapter, query.section.as_ref(), Kind::Section)?;
        validate(&self.adapter, query.user.as_ref(), Kind::User)?;
        validate_enums::<EnrollmentRole>(&query.roles)?;
        if !query.statuses.is_empty() {
            return Err(Status::invalid_argument("statuses filter unsupported"));
        }
        let mut items = self.enrollments().await?;
        items.retain(|item| {
            matches_ref(query.section.as_ref(), item.section.as_ref())
                && matches_ref(query.user.as_ref(), item.user.as_ref())
                && (query.roles.is_empty()
                    || query.roles.iter().any(|role| item.roles.contains(role)))
        });
        let (enrollments, page) = list_page!(&self.adapter, "ListEnrollments", query, items);
        Ok(Response::new(ListEnrollmentsResponse {
            enrollments,
            page: Some(page),
        }))
    }
}
