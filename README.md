# Corvus

Corvus is Hawk²’s Rust adapter for exposing Blackbaud learning management resources to Talon through [LMSpec](https://github.com/hawk-2/LMSpec). It uses LMSpec’s Protocol Buffer types and gRPC service definitions, generated from the Git revision in `Cargo.lock`.

The upstream layer reads typed Blackbaud-shaped data. The mapping layer converts it into LMSpec resources, and Tonic services provide identity validation, filtering, and pagination. The included upstream serves synthetic data for integration with Talon.

## RPC coverage

| Service | Available RPCs |
|---|---|
| ProviderService | GetProviderInfo, GetConnectionInfo, GetCapabilities |
| AcademicService | GetCurrentUser, GetUser, GetTerm, ListTerms, GetCourse, ListCourses, GetSection, ListSections, GetEnrollment, ListEnrollments |
| ClassroomService | GetAssignment, ListAssignments, GetStudentAssignment, ListStudentAssignments, GetSubmission, ListSubmissions, ListTopics, ListMaterials, ListAnnouncements, UpdateStudentProgress |
| AssessmentService | GetGrade, ListGrades |
| FileService | GetFile, DownloadFile |
| TaskService | GetPersonalTask, ListPersonalTasks, CreatePersonalTask, UpdatePersonalTask, DeletePersonalTask |

The table shows fixture coverage. The Hunter profile also supports live current-user, course, section, marking-period, assignment, student assignment, topic, material, and announcement reads. Grade reads depend on gradebook visibility for the authenticated session. Organization, discussion, rubric, teacher assignment, grade, submission, and file upload RPCs on the registered services return `UNIMPLEMENTED`. SyncService and WorkloadService are unregistered. `GetCapabilities` reports supported filters and page limits. The [mapping notes](docs/blackbaud-mapping.md) describe coverage and the upstream contracts still needed.

## Build and run

Install Rust with Edition 2024 support, Cargo, Git, and the [Buf CLI](https://buf.build/docs/cli/). The first build resolves the locked Rust dependencies and LMSpec’s Buf dependency. The fixture server itself needs only loopback networking.

```sh
cargo build --locked
CORVUS_PROFILE=fixture cargo run --locked --bin corvus
```

The server binds to `127.0.0.1:50051`. It loads `.env` if present and respects `RUST_LOG`.

| `CORVUS_PROFILE` | Instance | Base URL | Timezone |
|---|---|---|---|
| `fixture` (default) | `corvus-fixture` | `https://example.invalid` | `America/New_York` |
| `hunter` | `hunterschools` | `https://hunterschools.myschoolapp.com` | `America/New_York` |
| `custom` | `CORVUS_INSTANCE_ID` | `CORVUS_BASE_URL` | `CORVUS_TIMEZONE` |

The Hunter profile requires an existing authorized school-web session supplied through `CORVUS_HUNTER_SESSION`, and a separate random local gRPC credential supplied through `CORVUS_GRPC_TOKEN` (at least 32 characters). Supply both through the process environment. Live RPCs require `Authorization: Bearer <local gRPC credential>` on loopback. Session acquisition and refresh remain external. The custom profile requires a separate upstream implementation.

```sh
grpcurl -plaintext 127.0.0.1:50051 list
grpcurl -plaintext -d '{}' 127.0.0.1:50051 lmspec.provider.v1.ProviderService/GetProviderInfo
grpcurl -plaintext -d '{}' 127.0.0.1:50051 lmspec.academic.v1.AcademicService/ListSections
grpcurl -plaintext -d '{"page":{"pageSize":2}}' 127.0.0.1:50051 lmspec.classroom.v1.ClassroomService/ListAssignments
```

## Development

```sh
cargo fmt --all -- --check
cargo check --locked
cargo test --locked
cargo clippy --all-targets --all-features --locked -- -D warnings
```

Tests use synthetic fixtures, local HTTP mocks, and an ephemeral loopback gRPC server. The fixture identity is reserved for synthetic records. An institutional deployment requires an authorized upstream, authentication and per-connection authorization, and review of link and HTML handling before private records can be served.

## License

[MIT](LICENSE) © 2026 Hawk². Corvus is an independent project and is unaffiliated with Blackbaud.
