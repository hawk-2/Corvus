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

const METHODS: &[&str] = &[
    "lmspec.provider.v1.ProviderService/GetProviderInfo",
    "lmspec.provider.v1.ProviderService/GetConnectionInfo",
    "lmspec.provider.v1.ProviderService/GetCapabilities",
    "lmspec.academic.v1.AcademicService/GetCourse",
    "lmspec.academic.v1.AcademicService/ListCourses",
    "lmspec.academic.v1.AcademicService/GetSection",
    "lmspec.academic.v1.AcademicService/ListSections",
];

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
                    minor: 0,
                    patch: 0,
                }],
                implementation_url: Some("https://github.com/hawk-2/Corvus".into()),
                ..Default::default()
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
                established_at: Some(self.adapter.established_at.clone()),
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

        let methods = if request.methods.is_empty() {
            METHODS.iter().map(|s| s.to_string()).collect::<Vec<_>>()
        } else {
            request.methods
        };

        let methods = methods
            .into_iter()
            .map(|method| {
                let supported = METHODS.contains(&method.as_str());

                let academic = method.starts_with("lmspec.academic.");

                MethodCapability {
                    method,
                    support: if !supported {
                        SupportLevel::Unsupported as i32
                    } else if academic {
                        SupportLevel::Partial as i32
                    } else {
                        SupportLevel::Full as i32
                    },

                    authorization: if supported {
                        AuthorizationStatus::Allowed as i32
                    } else {
                        AuthorizationStatus::Unspecified as i32
                    },

                    limitation: if supported && academic {
                        Some("Fixture-backed academic data".into())
                    } else {
                        None
                    },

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
