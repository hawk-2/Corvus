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

The `hunter` profile needs an authorized school-web session and a separate random local gRPC credential. The profile works with any Blackbaud K-12 instance, not only Hunter Schools. Create the session with the bundled `corvus-login` binary; it uses the same browser handoff and [capture userscript](https://raw.githubusercontent.com/TogiFerretFerret/blackbaud-tui/main/capture.user.js) as Bromine. Install that userscript once in Tampermonkey or Violentmonkey, then run:

```sh
cargo run --locked --bin corvus-login -- student@hunterschools.org
```

Pass a full school email and the command derives the email domain for the sign-in hint. For another school, name its `myschoolapp.com` instance:

```sh
cargo run --locked --bin corvus-login -- student@stlukes.org --instance stlukes
```

`--instance` is the part before `.myschoolapp.com`; it defaults to `hunterschools`. With a bare username instead of a full email, also pass `--email-domain school.org`, or set `CORVUS_INSTANCE` and `CORVUS_EMAIL_DOMAIN`. The command opens the Blackbaud sign-in page, waits for the userscript callback on `127.0.0.1:8420`, and writes `~/.corvus/session.json` with mode 0600. Use `--no-open` to print the URL instead, `--timeout SECONDS` to change the five-minute wait, or `--session-file PATH` to choose another location.

Start the server with a local gRPC credential:

```sh
export CORVUS_GRPC_TOKEN="$(openssl rand -hex 32)"
CORVUS_PROFILE=hunter cargo run --locked --bin corvus
```

Corvus reads `CORVUS_HUNTER_SESSION` when it is set and otherwise loads the saved file. The saved file records the school instance, so Corvus contacts the same upstream you signed in to. Set `CORVUS_SESSION_FILE` to load a different path. Both processes stay on loopback. Give Kestrel only `CORVUS_GRPC_TOKEN`; the Blackbaud session stays with Corvus. Rerun `corvus-login` when the saved session expires.

The `custom` profile now uses the same live upstream. It is useful when the instance is configured explicitly instead of read from the session:

```sh
CORVUS_PROFILE=custom \
CORVUS_INSTANCE_ID=stlukes \
CORVUS_BASE_URL=https://stlukes.myschoolapp.com \
CORVUS_TIMEZONE=America/New_York \
cargo run --locked --bin corvus
```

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
