# Blackbaud mapping

Bromine’s `client.rs`, `models.rs`, `json.rs`, and `text.rs` informed the mappings. Corvus uses its own typed wire structs. The fixture groups captures and supplies explicit stable IDs or request context where Bromine’s reader did not establish them.

| Bromine read path | Corvus mapping and limits |
|---|---|
| Web app context and class groups | `UserInfo.UserId` identifies the caller. Academic groups map to Section and Course. Rooms and identifiers come from section info. Display names alone cannot identify users or organizations. |
| Section info and gradebook marking periods | Marking-period IDs and descriptions map to section-scoped grading-period Terms. Section duration labels and dates alone do not establish a term ID. No school-wide term hierarchy or Section.term relationship is inferred. |
| Section roster | Fixture user IDs link Users and Enrollments. Teacher type and explicit student enrollment type establish recognized roles. The inspected roster reader exposes names and role labels, so live roster identity is still unverified. |
| Class assignments and student assignment details | `AssignmentIndexId` identifies the section-facing LMSpec Assignment and joins grade and student records. `AssignmentId` is a separate Blackbaud identifier used by Bromine for task linkage. Corvus retains the provider type and maps common type names. Assignment descriptions keep their HTML content block. A true dropbox flag establishes file support. It leaves the requirement and attempt count unknown. |
| Assignment center and per-student detail | The detail status takes precedence. Center status is disregarded when detail is absent in Missing, Overdue, or DueToday buckets, where Bromine observed stale statuses. A completed status in Overdue or DueToday still counts unless the work is flagged missing, since the student sets it. Codes −1, 0, and 1 map to not started, in progress, and completed. Overdue and graded leave progress unspecified. Missing and late require explicit flags. Personal tasks are exposed separately through TaskService. |
| Submission results | A valid last-submit timestamp establishes submitted status. A saved timestamp alone leaves status unspecified. The latest submission link requires a unique latest submitted timestamp. The fixture supplies submission IDs. Bromine’s submission reader does not expose IDs, attempts, or return times. |
| Student gradebook | A student-visible points value yields a published grade. Exempt grades suppress points, including provider placeholders. Zero and extra credit are preserved. Counted status comes from the wire indicator or explicit exemption. Feedback-only rows keep unspecified grade status. Corvus omits ungraded rows without feedback and preserves points units. Withheld, draft, textual, and pass/fail grade semantics remain unverified. |
| Section topics and topic content | Topic index IDs identify topic instances. Fixture parent IDs express hierarchy. Topic content becomes Material with HTML, a file block, or an approved synthetic hyperlink. Hunter exposes `ContentIndexId` for individual items. Live material IDs pair the topic index and the content index to scope identity to the visible topic. Items without a positive content index are omitted. |
| Section announcements | Titles, HTML, and publication timestamps map to Announcement. The fixture supplies announcement and author IDs. Bromine’s reader exposes the author name alone. Live announcements use the observed `Id` field and leave author references absent. |
| Class files, personal files, and downloads | Fixture file IDs resolve through FileService. SHA-256 and byte ranges apply to synthetic bytes. Blackbaud download paths are omitted from LMSpec output. Personal and class file enumeration have no standalone LMSpec list RPC. |
| Activity feed and personal tasks | Feed entries and tick cursors do not establish resource history, deletions, or synchronization guarantees. Discussion threads and rubric structures require a source contract. |

## Resource identity and time

Every reference uses provider `blackbaud`, the configured instance, the LMSpec kind, and a provider-specific ID. Courses keep the existing `synthetic:<lead section ID>` encoding. Enrollments use `section:user`; student assignments and grades use `assignment index:student`; terms use `section:marking period`. Components are positive decimal IDs with a colon between them. Identical display names leave identities distinct.

Required identifiers accept integers and decimal strings. They reject the provider’s missing sentinel and nonpositive IDs. Optional numeric values preserve zero and recognize `-2147483648` as missing. Boolean and integer flags distinguish explicit false from missing values.

Offset-aware timestamps retain their instant. Naive Blackbaud times such as `11/2/2026 9:00 AM` use the configured IANA zone. Invalid dates, date-only values, ambiguous wall times, and nonexistent wall times leave the timestamp absent. LMSpec needs a local-date field to preserve date-only deadline precision.

## Pagination and synchronization

Lists sort by resource ID and return the exact filtered count for that response. Continuation tokens bind the offset to the RPC, serialized filters, instance, and adapter connection. The local connection has a single fixture authorization context. Changing filters or restarting the adapter invalidates outstanding tokens. Pagination carries no snapshot guarantee.

SyncService remains unregistered. A snapshot implementation needs a bounded capture lifecycle, scope validation, expiry, and stable reads of the captured resources. Incremental sync additionally needs authoritative change cursors and deletion evidence. Activity feed ticks alone cannot provide those guarantees.

The fixture data includes links and HTML for synthetic content. An authorized live integration must verify actual source identifiers and establish link and HTML handling before exposing institutional content.


## Live Hunter context and assignments

The Hunter profile uses the existing session cookie only on the configured Hunter Schools HTTPS origin. It checks its web context for an authenticated user before reading the student assignment list for each lead section. An anonymous context maps to `UNAUTHENTICATED`. The live assignment list provides title, type, due date, and major flag. Student assignment state joins the signed-in student’s center rows to the visible assignment list. The first occurrence in Bromine’s bucket order wins for duplicates. A single assignment lookup fills in available instructions, assigned time, and grading policy from the student detail response. The mapper selects shared fields and omits submissions and attachments. The loopback gRPC server requires its own bearer credential for resource calls.


Hunter marking periods come from the visible lead sections. Gradebook requests always use the signed-in student ID resolved from context. A section filter restricts the upstream calls to that section. Gradebook visibility is evaluated per section and marking period. Lists include only records from accessible gradebooks and return `PERMISSION_DENIED` if every requested gradebook denies access. Other upstream failures propagate.


Live content reads use section topics, topic content, and section announcements visible to the signed-in session. HTML keeps structural and emphasis tags and drops attributes, links, images, scripts, and styles. File paths and download URLs remain outside the live responses. Live topic hierarchy, link and file metadata, roster identity, and historical assignment completeness still require additional coverage.


## Personal task writes

Corvus assigns personal tasks a separate resource kind and uses the upstream task ID. The authenticated context supplies the owner. The assignment center is checked for a matching personal-task row before any update or deletion. Creates on Hunter require a title and due time and begin at not started. Updates can change the title, section, deadline, or progress. The Hunter school-web API requires an unambiguous local minute for deadlines and preserves an existing assignment linkage unless the task is moved to a different section or unlinked. Rich content, priority, and completion time are unavailable through this provider interface.

Blackbaud does not expose atomic preconditions or durable request deduplication on these routes. Corvus advertises this and rejects ETag and request-ID controls. A client that loses a write response should reread before deciding whether to issue another write. Fixture task state is in memory and shared across requests to the fixture adapter.

Student progress writes check the resource owner against the authenticated context and verify the assignment remains visible. For completion, Corvus checks whether Hunter requires a file submission and whether it records a submission time. Unknown submission policy or an unsubmitted dropbox blocks completion. Submission content is excluded from these checks. Teacher assignment writes remain outside this contract.
