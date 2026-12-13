# Corvus

**A Blackbaud interoperability adapter for LMSpec, written in Rust.**

[![Language](https://img.shields.io/badge/language-Rust-orange)](https://www.rust-lang.org/)
[![Protocol](https://img.shields.io/badge/protocol-gRPC-blue)](https://grpc.io/)
[![Schema](https://img.shields.io/badge/schema-LMSpec-8957e5)](https://github.com/hawk-2/LMSpec)
[![Version](https://img.shields.io/badge/version-0.1.0-8957e5)]()
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

Corvus translates Blackbaud learning management resources into standardized [LMSpec](https://github.com/hawk-2/LMSpec) resources, exposing a strongly typed, provider-independent gRPC interface.

Developed by **Hawk²** as part of the Talon ecosystem.

## Architecture

```text
┌──────────────────────────────┐
│       Blackbaud LMS          │
└──────────────┬───────────────┘
               │ HTTPS / JSON
┌──────────────▼───────────────┐
│            Corvus            │
│                              │
│  Transport & Session         │
│  Response Normalization      │
│  Resource Mapping            │
│  Identity Resolution         │
│  gRPC Service Implementation │
└──────────────┬───────────────┘
               │ LMSpec / Protobuf
┌──────────────▼───────────────┐
│     Talon / LMSpec Clients   │
└──────────────────────────────┘
```

Corvus consumes LMSpec's canonical Protocol Buffer definitions directly, using generated Rust types and service interfaces rather than maintaining a separate schema.

## Features

- Asynchronous Rust implementation using Tokio and Tonic.
- Strongly typed Protocol Buffer resources.
- Stable, provider-scoped resource identities.
- Cross-instance resource reference validation.
- Blackbaud response normalization.
- Synthetic course identity resolution.
- Configurable institutional profiles.
- IANA timezone support.
- Provider capability discovery.
- gRPC server reflection.
- Deterministic fixture-based development.
- Structured gRPC error translation.

## Implementation Status

| LMSpec service | Status |
|---|---|
| ProviderService | Implemented |
| AcademicService | Partial |
| ClassroomService | Planned |
| AssessmentService | Planned |
| FileService | Planned |
| SyncService | Planned |
| WorkloadService | Planned |

Corvus currently supports the following RPCs:

- `ProviderService/GetProviderInfo`
- `ProviderService/GetConnectionInfo`
- `ProviderService/GetCapabilities`
- `AcademicService/GetCourse`
- `AcademicService/ListCourses`
- `AcademicService/GetSection`
- `AcademicService/ListSections`

The current implementation operates in fixture mode. Authorized live upstream integration is under development.

## Getting Started

### Prerequisites

- Rust toolchain with Edition 2024 support
- Cargo
- [Buf CLI](https://buf.build/docs/cli/)
- Git
- grpcurl (optional, for service inspection)

### Build

```sh
git clone https://github.com/hawk-2/Corvus.git
cd Corvus

cargo build --locked
```

LMSpec is resolved directly from its Git repository. Protocol Buffer bindings are generated during compilation.

### Configuration

Copy the example environment configuration:

```sh
cp .env.example .env
```

Corvus supports three institutional profiles:

| Profile | Description |
|---|---|
| `fixture` | Synthetic development environment |
| `hunter` | Hunter Schools Blackbaud instance |
| `custom` | User-defined Blackbaud instance |

The default configuration requires no external account or credentials.

```dotenv
CORVUS_PROFILE=fixture
RUST_LOG=info
```

For a custom institution:

```dotenv
CORVUS_PROFILE=custom
CORVUS_INSTANCE_ID=my-school
CORVUS_BASE_URL=https://example.myschoolapp.com
CORVUS_TIMEZONE=America/New_York
```

Live institutional profiles are reserved for authorized upstream integration and are not currently supported by the fixture server.

### Run

```sh
cargo run --bin corvus
```

The development server listens on:

```text
127.0.0.1:50051
```

### Inspect

Discover registered services:

```sh
grpcurl -plaintext localhost:50051 list
```

Retrieve provider information:

```sh
grpcurl -plaintext -d '{}' localhost:50051 \
    lmspec.provider.v1.ProviderService/GetProviderInfo
```

List academic sections:

```sh
grpcurl -plaintext -d '{}' localhost:50051 \
    lmspec.academic.v1.AcademicService/ListSections
```

## Project Structure

```text
Corvus/
├── Cargo.toml
├── Cargo.lock
├── README.md
├── .env.example
├── fixtures/
│   └── context.json
├── src/
│   ├── lib.rs
│   ├── adapter.rs
│   ├── config.rs
│   ├── error.rs
│   ├── identity.rs
│   ├── pagination.rs
│   ├── bin/
│   │   └── corvus.rs
│   ├── blackbaud/
│   │   ├── auth.rs
│   │   ├── client.rs
│   │   ├── endpoints.rs
│   │   ├── models.rs
│   │   ├── session.rs
│   │   └── mod.rs
│   ├── mapping/
│   │   ├── academic.rs
│   │   ├── assessment.rs
│   │   ├── classroom.rs
│   │   ├── files.rs
│   │   └── mod.rs
│   └── services/
│       ├── academic.rs
│       ├── assessment.rs
│       ├── classroom.rs
│       ├── files.rs
│       ├── provider.rs
│       ├── sync.rs
│       └── mod.rs
└── tests/
    ├── config.rs
    ├── identity.rs
    ├── integration.rs
    └── mapping.rs
```

## Technology Stack

| Component | Technology |
|---|---|
| Language | Rust |
| Async runtime | Tokio |
| RPC framework | Tonic |
| Serialization | Prost / Protocol Buffers |
| HTTP transport | Reqwest / Rustls |
| JSON deserialization | Serde |
| Schema compilation | Buf |
| Timezone handling | Chrono / Chrono-TZ |
| Observability | Tracing |
| Interface specification | LMSpec |

## Development

```sh
cargo fmt --all
cargo check --locked
cargo test --locked
```

### Design Principles

**Specification-first.** LMSpec is the authoritative interface. Corvus does not maintain competing resource definitions.

**Explicit capabilities.** Unsupported operations are represented explicitly rather than silently emulated.

**Stable identity.** Resources are identified by their provider, instance, resource kind, and provider-specific identifier.

**Semantic fidelity.** Provider-specific data is normalized without inventing unavailable information.

**Isolation.** Institutional identity and authorization boundaries must remain distinct.

**Testability.** Mapping and service behavior can be tested independently of external network availability.

## Roadmap

- [x] LMSpec Rust integration
- [x] Resource identity infrastructure
- [x] Blackbaud response normalization
- [x] Institutional configuration
- [x] Provider discovery
- [x] Course and section mapping
- [x] gRPC server and reflection
- [x] Fixture-backed service verification
- [ ] Assignment and submission mapping
- [ ] Student assignment state
- [ ] ClassroomService implementation
- [ ] Assessment and rubric mapping
- [ ] File transfer services
- [ ] Authorized upstream integration
- [ ] Production authentication and connection isolation
- [ ] Incremental resource synchronization
- [ ] LMSpec conformance testing
- [ ] Production deployment

## Security

Corvus is intended for authorized interoperability with Blackbaud instances.

The development server binds to loopback and uses synthetic data. It is not intended for public deployment in its current state.

Credentials, session information, and private educational records must not be committed to the repository.

## Related Projects

- [LMSpec](https://github.com/hawk-2/LMSpec) — Learning Management Specification.
- **Talon** — LMSpec-native learning management and intelligent academic scheduling platform.

## License

Corvus is licensed under the [MIT License](LICENSE).

Copyright (c) 2026 Hawk²

## Disclaimer

Corvus is an independent interoperability project and is not affiliated with, endorsed by, or maintained by Blackbaud.

---

Developed by **Hawk²** · 2026
