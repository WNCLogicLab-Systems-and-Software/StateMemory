# StateMemory03B-05 hardware capability and reliability contract

Protected accepted baseline:88c5599cb54e722be649ac62714de9c534e32806,
tree b4941d74d150369b1d7f1de116ca650668410f80. Owner forwarding accepts04B/C1
with their documented limitations. No historical records or accepted commits are rewritten.

## Capability audit and narrow extension

The three existing Core collectors and IDs remain authoritative:
core-hardware/system:hardware, core-graphics/graphics:cardN and
core-storage/storage:device. Existing subjects are not rekeyed. Hardware helper
code replaces their former bodies rather than observing in parallel. Existing
Core16result groups, V2 schema4, protocol1, attribution and generated manifest
remain. Frozen Python V1 stays untouched.

| Source | Existing behavior | Narrow extension | Completeness/limits |
|---|---|---|---|
| proc/cpuinfo | first model and counted processor lines | validated unique logical indices; model set; physical socket/core pairs only when complete; allowlisted common instruction capabilities and x86 virtualization flags |1MiB; malformed/duplicate IDs or incomplete supplied topology degrade. No inferred missing topology. Logical and physical counts describe OS-visible supplied topology. Architecture is collector build target, not an inference from a foreign CPU fixture. |
| proc/meminfo | MemTotal | strict positive kB total and explicit os_visible capacity basis |64KiB; no free/available/utilization collection or physicalDIMM inference. Swap expansion deferred. |
| sys/class/dmi/id | six non-unique descriptive strings | fixed allowlist adds board vendor and BIOS release date | only sys_vendor/product_name/product_version/board_vendor/board_name/bios_vendor/bios_version/bios_date. No serial/UUID/asset/TPM tables. Empty readable DMI is unavailable; absent interface unsupported. At least one recognized platform fact is required for complete hardware row. Missing optional attributes unsupported; denied/malformed optional reads incomplete. |
| sys/class/drm/cardN | PCI IDs, driver link and render node shape | per-component opaque refs, explicit driver absence/failure, dedicated VRAM only from mem_info_vram_total, guarded render attribution |64KiB per read,256class entries. Installed components remain separate. No selected graphics device, integrated/discrete classification, CUDA/ROCm/Vulkan/runtime claims or driver installation. Optional dedicated VRAM failure does not erase prior VRAM; shared memory is never relabeled dedicated. Driver version/runtime capability expansion deferred where no existing reliable source. |
| sys/block | size in512-byte sectors/bytes, removable/rotational/vendor/model | whole/logical/partition role, one-level partition enumeration and opaque parent relation, optional controller-local namespace index |64KiB per read,256entries per directory and256total resulting records. No filesystem/mount content read, UUID, serial, WWID or aggregate capacity sum. Partitions/logical capacities are nonadditive. Existing loop/ram exclusion retained. Physical media/interface and removable persistence are not inferred beyond reported attributes. |

Hardware source reads reuse confined directory admission and pin parent descriptors.
Regular/pseudo-files are opened O_NOFOLLOW/O_NONBLOCK, streamed with a cap and
revalidated by file/directory identities and source resolution. Sysfs class links
may resolve only within the same explicit sys subtree; fixture proc/sys roots
never grant unrelated roots. Directory enumeration is bounded, retains errors,
and revalidates its pinned directory so replacement cannot establish absence.
This is bounded metadata collection, not a complete filesystem sandbox or an
atomic multi-source hardware snapshot. No external hardware utility is invoked.
Other existing Core collectors are not expanded.

## Source and coverage semantics

Each new hardware state has hardware_observation with complete, sources and
retained_fields. Sources distinguish observed, verified_absent, unsupported,
unavailable, permission_denied and malformed. Missing optional interfaces are
unsupported rather than invented false/zero facts; required unreadable fields
make their row incomplete. Driver link absence is verified only with the device
itself accessible. A broken/unresolvable driver link is unavailable.

Raw preview completeness describes current observations, without DB retention.
Persisted completeness and coverage also account for retained old fields. A
successful individual read cannot certify the whole inventory. Effective
coverage stays degraded when an optional previously observed field is retained;
last_success_at does not advance. Incomplete enumeration prevents authoritative
removal and retains unobserved rows with inventory=unavailable. Fully admitted,
complete empty enumeration can remove components. Valid absence and failed
observation are distinct.

Per-row first/changed/verified clocks remain the existing clocks. Partial
observations may update independently observed facts but never advance their
whole-row last_verified_at. First partial rows retain a null verification clock;
new hardware markers suppress the legacy null-to-observed fallback only for
these rows. Legacy unmarked row clock behavior is unchanged. No per-field clocks
or migration are introduced. Row observation time is an attempt, not proof that
retained fields were re-observed.

The established single-card class render-node fallback remains compatible and
is explicitly labeled render_node_basis=single_card_class; it reports class
availability, not verified runtime/driver capability or physical attachment.
Broken links, denied per-device enumeration or unresolved multi-card links are
unavailable and retain applicable prior render evidence instead of zero.

## Conservative component identity

All ordinary references are opaque domain-separated SHA256 values. Graphics
uses admitted canonical device topology under the approved sys root; identical
names at different topology locations stay distinct. Storage uses that topology
plus a controller-local namespace index when available. Without a reliable
namespace distinction its reference also includes the current observed slot
name and identity_status=ambiguous. This is stable per observation location and
independent of the number of sibling devices. Namespace-backed name changes
can retain the same reference; other renumbering cannot establish continuity.
Partitions derive a reference from parent plus reported partition number.
A separate opaque location_ref captures the admitted controller/device anchor.
A temporarily unavailable namespace or device anchor retains applicable old
component/location evidence with explicit retained_fields; partition relations
use the final retained parent only when the historical parent location and
partition number agree. Recovery at the same verified anchor emits no change.
Known conflicting model/vendor/partition evidence prevents this retention.
Namespace probes prefer the block-node nsid, with the fixed device/nsid source
used only when the first source is absent. Neither is a unique hardware ID.

No serial/UUID/MAC/WWID or firmware identifier supplies identity. No permanent
physical identity or replacement authentication is claimed. Matching topology
can be reused by a replacement. Conflicting verified model/vendor/device or
parent/partition evidence prevents inappropriate retained-field merging. Failure
to resolve an existing device anchor may retain its prior ref only as explicitly
incomplete evidence. Storage roles distinguish whole devices, logical kernel
nodes and partitions; whole_device does not prove a specific physical medium.

## Meaningful change and recovery

Previously known and currently observed configuration changes generate existing
core_state_changed events: CPU topology/capability/model, memory capacity,
GPU/driver, storage size and firmware values. Confirmed component addition and
complete-scope removal retain existing discover/remove events. Missing reads and
recovery, retained markers/coverage/reference-quality changes and newly learned
fields do not manufacture hardware changes. Independently confirmed changed
facts remain useful in a partial row. CPU clock samples, MemFree, temperature,
power-state samples and utilization do not enter the new static hardware facts.
Existing Core temperature/power/pressure ignored-field rules remain intact.
No benchmark, stress test, monitoring loop or hardware action is added.

## Interfaces, authorization and compatibility

Core preview, V2 snapshot/live state, generic evidence preview, Computer Map,
existing history and diagnostic coverage reuse existing Core state/coverage
records. Scoped snapshot/ComputerMap reads use the accepted scoped evidence
reader to filter before JSON decoding. Read-only legacy schema1..3 uses the
existing legacy metadata attribution reader before decoding, without migration;
hidden malformed profile payloads cannot
interfere with visible Core hardware. No new diagnostic API or protocol version.

Manifest-owned Systems/Hardware.md and Systems/hardware.json expose the same
scoped facts, source status, retained fields and existing clocks. They are
published as Core projection during reconciliation and visibility refresh;
Core metrics report their generation separately from the accepted compatibility
semantic-projection metrics. No empty hardware page is invented before hardware
evidence/coverage exists. Core revocation prunes only manifest-owned unchanged
hardware outputs through existing profile cleanup; historical SQLite evidence
remains. Human-authored or modified files stay protected.

Authorization/profile/consent source behavior is unchanged. Core hardware is
not a new consent grant. Empty scope, missing/malformed policy and hidden-profile
rules remain. The Developer repository_relationships option and all Git,
chronology, bounded-process and source-capture contracts remain unchanged.
No schema, dependency or version change. Healthy frozen Python V1 wire parity
is retained; Rust hardware adds V2 structural facts rather than Python features.

## Synthetic-only qualification boundary

The original verifier would sample live default Core sources. The verifier now
sets STATEMEMORY_CORE_FIXTURE_ROOT to its disposable synthetic proc/sys tree.
CorePaths::under creates fixed paths; default paths use the fixture only under
both development isolation flags, and an invalid requested fixture can never
fall back to the workstation. Fixture-mode Core preview retains all16group IDs
but marks desktop/service probes unsupported rather than querying live state.
This test-source override grants no profile or production access. Original
verifier assertions are unchanged. No live owner inventory is used as a fixture.

Local native qualification is separate from physical/production, Chief review
and owner acceptance. Original resident authorization30+disabled5+malformed5
repetitions are required;120onlyif shared authorization semantics change. No
production inspections, Git network, push, main merge, installation, driver or
firmware changes, mounts, public distribution, licensing or03B-06 work.
