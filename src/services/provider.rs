use lmspec::provider::v1::{provider_service_server::ProviderService, *};

use tonic::{Request, Response, Status};

use crate::{adapter::Adapter, identity::PROVIDER_ID};

#[derive(Clone)]
pub struct ProviderRpc {
    adapter: Adapter,
}

impl ProviderRpc {
    pub fn new(adapter: Adapter) -> Self {
        Self { adapter }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Domain {
    Provider,
    Context,
    Academic,
    Terms,
    Classroom,
    Assignments,
    StudentAssignments,
    SectionContent,
    Tasks,
    ProgressWrites,
    Grades,
    Files,
    Downloads,
    Unsupported,
}

struct Method {
    name: &'static str,
    domain: Domain,
    filters: &'static [&'static str],
}

impl Method {
    const fn read(name: &'static str, domain: Domain, filters: &'static [&'static str]) -> Self {
        Self {
            name,
            domain,
            filters,
        }
    }

    const fn unsupported(name: &'static str) -> Self {
        Self::read(name, Domain::Unsupported, &[])
    }
}

const SERVICES: &[(&str, &[Method])] = &[
    (
        "lmspec.provider.v1.ProviderService",
        &[
            Method::read("GetProviderInfo", Domain::Provider, &[]),
            Method::read("GetConnectionInfo", Domain::Provider, &[]),
            Method::read("GetCapabilities", Domain::Provider, &[]),
        ],
    ),
    (
        "lmspec.academic.v1.AcademicService",
        &[
            Method::read("GetCurrentUser", Domain::Context, &[]),
            Method::unsupported("GetOrganization"),
            Method::unsupported("ListOrganizations"),
            Method::read("GetUser", Domain::Academic, &[]),
            Method::read("GetTerm", Domain::Terms, &[]),
            Method::read("ListTerms", Domain::Terms, &["kinds"]),
            Method::read("GetCourse", Domain::Context, &[]),
            Method::read("ListCourses", Domain::Context, &[]),
            Method::read("GetSection", Domain::Context, &[]),
            Method::read("ListSections", Domain::Context, &["course"]),
            Method::read("GetEnrollment", Domain::Academic, &[]),
            Method::read(
                "ListEnrollments",
                Domain::Academic,
                &["section", "user", "roles"],
            ),
        ],
    ),
    (
        "lmspec.classroom.v1.ClassroomService",
        &[
            Method::read("GetAssignment", Domain::Assignments, &[]),
            Method::read(
                "ListAssignments",
                Domain::Assignments,
                &["section", "kinds"],
            ),
            Method::unsupported("CreateAssignment"),
            Method::unsupported("UpdateAssignment"),
            Method::unsupported("DeleteAssignment"),
            Method::unsupported("PublishAssignment"),
            Method::read("GetStudentAssignment", Domain::StudentAssignments, &[]),
            Method::read(
                "ListStudentAssignments",
                Domain::StudentAssignments,
                &[
                    "student",
                    "section",
                    "assignment",
                    "progress_statuses",
                    "missing",
                    "exempt",
                ],
            ),
            Method::read("UpdateStudentProgress", Domain::ProgressWrites, &[]),
            Method::read("GetSubmission", Domain::Classroom, &[]),
            Method::read(
                "ListSubmissions",
                Domain::Classroom,
                &["assignment", "author", "statuses"],
            ),
            Method::unsupported("CreateSubmission"),
            Method::unsupported("UpdateSubmission"),
            Method::unsupported("SubmitSubmission"),
            Method::unsupported("WithdrawSubmission"),
            Method::read("ListTopics", Domain::SectionContent, &["section", "parent"]),
            Method::read(
                "ListMaterials",
                Domain::SectionContent,
                &["section", "topic", "kinds"],
            ),
            Method::read("ListAnnouncements", Domain::SectionContent, &["section"]),
            Method::unsupported("ListDiscussions"),
            Method::unsupported("ListDiscussionPosts"),
            Method::unsupported("CreateDiscussionPost"),
        ],
    ),
    (
        "lmspec.assessment.v1.AssessmentService",
        &[
            Method::read("GetGrade", Domain::Grades, &[]),
            Method::read(
                "ListGrades",
                Domain::Grades,
                &["student", "assignment", "section", "statuses"],
            ),
            Method::unsupported("CreateGrade"),
            Method::unsupported("UpdateGrade"),
            Method::unsupported("PublishGrade"),
            Method::unsupported("GetRubric"),
            Method::unsupported("ListRubrics"),
        ],
    ),
    (
        "lmspec.files.v1.FileService",
        &[
            Method::read("GetFile", Domain::Files, &[]),
            Method::read("DownloadFile", Domain::Downloads, &[]),
            Method::unsupported("UploadFile"),
        ],
    ),
    (
        "lmspec.tasks.v1.TaskService",
        &[
            Method::read("GetPersonalTask", Domain::Tasks, &[]),
            Method::read(
                "ListPersonalTasks",
                Domain::Tasks,
                &["owner", "section", "progress_statuses"],
            ),
            Method::read("CreatePersonalTask", Domain::Tasks, &[]),
            Method::read("UpdatePersonalTask", Domain::Tasks, &[]),
            Method::read("DeletePersonalTask", Domain::Tasks, &[]),
        ],
    ),
];

pub(crate) fn service_names() -> impl Iterator<Item = &'static str> {
    SERVICES.iter().map(|(name, _)| *name)
}

#[tonic::async_trait]
impl ProviderService for ProviderRpc {
    async fn get_provider_info(
        &self,
        _: Request<GetProviderInfoRequest>,
    ) -> Result<Response<GetProviderInfoResponse>, Status> {
        Ok(Response::new(GetProviderInfoResponse {
            provider: Some(Provider {
                id: PROVIDER_ID.into(),
                display_name: "Blackbaud".into(),
                homepage_url: Some("https://www.blackbaud.com".into()),
                ..Default::default()
            }),

            adapter: Some(AdapterInfo {
                name: "Corvus".into(),
                version: env!("CARGO_PKG_VERSION").into(),
                protocol_versions: vec![ProtocolVersion {
                    major: 1,
                    minor: 1,
                    patch: 0,
                }],
                conformance_profiles: if self
                    .adapter
                    .upstream
                    .fixture_domains()
                    .is_some_and(|f| f.classroom)
                {
                    vec!["core.v1".into(), "student-read.v1".into()]
                } else {
                    vec!["core.v1".into()]
                },
                implementation_url: Some("https://github.com/hawk-2/Corvus".into()),
            }),
        }))
    }

    async fn get_connection_info(
        &self,
        _: Request<GetConnectionInfoRequest>,
    ) -> Result<Response<GetConnectionInfoResponse>, Status> {
        Ok(Response::new(GetConnectionInfoResponse {
            connection: Some(ConnectionInfo {
                id: self.adapter.connection_id.clone(),

                instance: Some(ProviderInstance {
                    id: self.adapter.config.instance_id.clone(),
                    provider_id: PROVIDER_ID.into(),
                    base_url: Some(self.adapter.config.base_url.to_string()),
                    timezone: Some(self.adapter.config.timezone.to_string()),
                    ..Default::default()
                }),

                status: ConnectionStatus::Active as i32,
                established_at: Some(self.adapter.established_at),
                expires_at: None,
            }),
        }))
    }

    async fn get_capabilities(
        &self,
        request: Request<GetCapabilitiesRequest>,
    ) -> Result<Response<GetCapabilitiesResponse>, Status> {
        let request = request.into_inner();

        if request.scope.is_some() {
            return Err(Status::unimplemented(
                "Resource-scoped capabilities not implemented",
            ));
        }

        let fixture = self.adapter.upstream.fixture_domains();
        let school_web = self.adapter.upstream.school_web();
        let declarations = || {
            SERVICES.iter().flat_map(|(service, methods)| {
                methods
                    .iter()
                    .map(move |method| (format!("{service}/{}", method.name), method))
            })
        };
        let requested = if request.methods.is_empty() {
            declarations().map(|(name, _)| name).collect()
        } else {
            request.methods
        };
        let methods = requested
            .into_iter()
            .map(|name| {
                let declaration = declarations()
                    .find(|(method, _)| *method == name)
                    .map(|(_, method)| method);
                let domain = declaration.map_or(Domain::Unsupported, |method| method.domain);
                let available = match domain {
                    Domain::Provider => true,
                    Domain::Context => fixture.is_some() || school_web,
                    Domain::Assignments | Domain::StudentAssignments | Domain::SectionContent => {
                        fixture.is_some_and(|f| f.classroom) || school_web
                    }
                    Domain::Academic => fixture.is_some_and(|f| f.academic),
                    Domain::Terms => fixture.is_some_and(|f| f.terms) || school_web,
                    Domain::Classroom => fixture.is_some_and(|f| f.classroom),
                    Domain::Tasks => fixture.is_some() || school_web,
                    Domain::ProgressWrites => fixture.is_some_and(|f| f.classroom) || school_web,
                    Domain::Grades => fixture.is_some_and(|f| f.grades) || school_web,
                    Domain::Files => fixture.is_some_and(|f| f.files),
                    Domain::Downloads => fixture.is_some_and(|f| f.files) || school_web,
                    Domain::Unsupported => false,
                };
                let support = match (available, domain) {
                    (false, _) => SupportLevel::Unsupported,
                    (true, Domain::Provider) => SupportLevel::Full,
                    (true, _) => SupportLevel::Partial,
                };
                let list = available && declaration.is_some_and(|m| m.name.starts_with("List"));
                let writable_fields: Option<&[&str]> = match declaration.map(|m| m.name) {
                    Some("CreatePersonalTask") if school_web => Some(&["title", "due_at"]),
                    Some("CreatePersonalTask" | "UpdatePersonalTask") => {
                        Some(&["title", "section", "due_at", "progress"])
                    }
                    Some("UpdateStudentProgress") => Some(&["progress"]),
                    Some("DeletePersonalTask") => Some(&[]),
                    _ => None,
                };
                MethodCapability {
                    method: name,
                    support: support as i32,
                    authorization: if school_web && domain == Domain::Grades {
                        AuthorizationStatus::Conditional
                    } else if available {
                        AuthorizationStatus::Allowed
                    } else {
                        AuthorizationStatus::Unspecified
                    } as i32,
                    supported_filters: list.then(|| prost_types::FieldMask {
                        paths: declaration
                            .into_iter()
                            .flat_map(|m| {
                                m.filters
                                    .iter()
                                    .filter(move |s| {
                                        !(school_web && m.name == "ListTopics" && **s == "parent")
                                    })
                                    .map(|s| (*s).to_owned())
                            })
                            .collect(),
                    }),
                    writable_fields: writable_fields.filter(|_| available).map(|fields| {
                        prost_types::FieldMask {
                            paths: fields.iter().map(|field| (*field).into()).collect(),
                        }
                    }),
                    supports_idempotency: writable_fields.filter(|_| available).map(|_| false),
                    concurrency: if available && writable_fields.is_some() {
                        ConcurrencySupport::None as i32
                    } else {
                        ConcurrencySupport::Unspecified as i32
                    },
                    maximum_page_size: list.then_some(crate::pagination::MAX_PAGE_SIZE as u32),
                    limitation: (support == SupportLevel::Partial).then(|| {
                        if school_web {
                            "Current Hunter session and visible student-scoped data".into()
                        } else {
                            "Synthetic fixture data only".into()
                        }
                    }),
                    ..Default::default()
                }
            })
            .collect();

        Ok(Response::new(GetCapabilitiesResponse {
            capabilities: Some(CapabilitySet {
                scope: None,
                methods,
            }),
        }))
    }
}
