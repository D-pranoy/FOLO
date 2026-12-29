# Decisions

Status: Accepted

Architecture decision records (ADRs) are the highest authority in the [documentation](../README.md). Each ADR records one decision area: its context, the decision, the alternatives considered and the consequences.

## Rules

- **ADRs are never edited after acceptance**, except for typos and links. To change a decision, write a new ADR that supersedes the old one, and set the old one's status to `Superseded by ADR-NNNN`.
- New ADRs use the [template](adr-template.md) and the next free number.
- An ADR is accepted when it is merged following the [workflow](../process/workflow.md).

## Register

| ADR | Title | Status |
|---|---|---|
| [0001](ADR-0001-documentation-is-the-source-of-truth.md) | Documentation is the source of truth | Accepted |
| [0002](ADR-0002-product-principles-and-scope.md) | Product principles and scope | Accepted |
| [0003](ADR-0003-system-roles.md) | System roles: controller, source, clients | Accepted |
| [0004](ADR-0004-implementation-languages-and-contracts.md) | Implementation languages and contracts | Accepted |
| [0005](ADR-0005-pipeline-and-data-model.md) | Pipeline and data model | Accepted |
| [0006](ADR-0006-spatial-model-zones-and-projection.md) | Spatial model, zones and projection | Accepted |
| [0007](ADR-0007-capabilities-adapters-and-flash-limiter.md) | Capabilities, adapters and the flash limiter | Accepted · D2's order superseded by [0036](ADR-0036-controller-output.md), D4 by [0033](ADR-0033-flash-limiter-off-by-default.md) |
| [0008](ADR-0008-networking-pairing-and-encryption.md) | Networking, pairing and encryption | Accepted |
| [0009](ADR-0009-client-access.md) | Client access | Accepted |
| [0010](ADR-0010-settings-persistence-and-migration.md) | Settings, persistence and migration | Accepted |
| [0011](ADR-0011-hyperion-provider.md) | Hyperion provider | Accepted |
| [0012](ADR-0012-wled-provider.md) | WLED provider | Accepted |
| [0013](ADR-0013-hue-provider-and-zone-sync.md) | Hue provider, managed configurations and zone sync | Accepted |
| [0014](ADR-0014-device-administration-scope.md) | Device administration scope | Accepted |
| [0015](ADR-0015-display-capture.md) | Display capture | Accepted (D5, D6, D9 amended by 0037) |
| [0016](ADR-0016-user-interface.md) | User interface | Accepted |
| [0017](ADR-0017-desktop-app-tray-autostart-and-service.md) | Desktop app, tray, start at sign-in and Windows service | Accepted |
| [0018](ADR-0018-packaging-and-supported-platforms.md) | Packaging and supported platforms | Accepted |
| [0019](ADR-0019-ci-cd-versioning-and-releases.md) | CI/CD, versioning, releases and supply chain | Accepted |
| [0020](ADR-0020-ota-updates.md) | OTA updates | Accepted |
| [0021](ADR-0021-content-packs.md) | Content packs | Accepted · D3's distribution amended by [0038](ADR-0038-content-library.md) |
| [0022](ADR-0022-home-assistant-integration-strategy.md) | Home Assistant integration strategy | Accepted |
| [0023](ADR-0023-legacy-code-and-licensing.md) | Legacy code and licensing | Accepted |
| [0024](ADR-0024-testing-strategy-and-device-safety.md) | Testing strategy and live-device safety | Accepted |
| [0025](ADR-0025-projection-mapping-groundwork.md) | Projection-mapping groundwork | Accepted |
| [0026](ADR-0026-branding-and-identifiers.md) | Branding and identifiers | Accepted |
| [0027](ADR-0027-governance-and-repository-settings.md) | Governance and repository settings | Accepted |
| [0028](ADR-0028-studio-features-carried-into-the-rebuild.md) | Studio features carried into the rebuild | Accepted |
| [0029](ADR-0029-visual-design-language.md) | Visual design language | Accepted |
| [0030](ADR-0030-rebuild-on-a-v1-branch.md) | The rebuild lands on a `v1` branch | Accepted |
| [0031](ADR-0031-linux-audio-capture.md) | Linux audio capture in the effect engine | Accepted |
| [0032](ADR-0032-local-source-link.md) | The effect engine's link to its node | Accepted |
| [0033](ADR-0033-flash-limiter-off-by-default.md) | The flash limiter is off by default, with epilepsy warnings | Accepted |
| [0034](ADR-0034-the-node-process.md) | The node process: folders, launches and its command line | Accepted |
| [0035](ADR-0035-serving-the-client-api.md) | Serving the client API | Accepted |
| [0036](ADR-0036-controller-output.md) | The controller's output: zones, projection and adapters | Accepted · D4 superseded by [0046](ADR-0046-same-target-id.md) |
| [0037](ADR-0037-display-capture-agent.md) | The display capture agent: its link, frames and Screen effect | Accepted |
| [0038](ADR-0038-content-library.md) | The content library and the built-in packs | Accepted |
| [0039](ADR-0039-following-a-changed-led-count.md) | Following a changed LED count | Accepted |
| [0040](ADR-0040-pairing-by-invite.md) | Pairing by invite, in detail | Accepted |
| [0041](ADR-0041-source-link-hardening.md) | Hardening the source link | Accepted |
| [0042](ADR-0042-python-client-library.md) | The Python client library | Accepted |
| [0043](ADR-0043-messages-over-the-source-link.md) | Messages over the source link | Accepted |
| [0044](ADR-0044-client-access-in-detail.md) | Client access, in detail | Accepted |
| [0045](ADR-0045-join-request-verification.md) | Verification codes that can't be forced | Accepted |
| [0046](ADR-0046-same-target-id.md) | The same target id on two provider instances is two targets | Proposed |
| [0047](ADR-0047-update-manifest-and-verification.md) | The update manifest and its verification | Accepted |
| [0049](ADR-0049-holding-light-output-until-the-warning-is-answered.md) | Light output is held until the photosensitivity warning is answered | Proposed |
| [0050](ADR-0050-external-surface-ingest.md) | External surface ingest | Proposed |
| [0051](ADR-0051-managing-a-source.md) | Managing a source: its kept configuration, packs and consumer controllers | Proposed |
| [0052](ADR-0052-approving-and-ordering-updates.md) | Checking for, approving and ordering updates | Proposed |
| [0053](ADR-0053-applying-updates.md) | Applying updates, health and rollback | Proposed |
| [0054](ADR-0054-the-linux-capture-agents-build-host.md) | The Linux capture agent's build host, and OpenSSL in the node | Proposed |
| [0055](ADR-0055-controller-image.md) | The controller image | Proposed |
| [0056](ADR-0056-role-switching.md) | Switching a node's role | Proposed |
| [0057](ADR-0057-surfaces-a-source-renders.md) | Which surfaces a source renders | Proposed |
| [0058](ADR-0058-picking-a-controller-to-ask.md) | Picking a controller to ask | Proposed |
| [0059](ADR-0059-admin-for-what-a-zone-syncs-to-hue.md) | Changing what a zone syncs to a Hue bridge needs admin | Proposed |
| [0060](ADR-0060-previews-rest-on-touch.md) | Effect previews rest on touch | Proposed |
