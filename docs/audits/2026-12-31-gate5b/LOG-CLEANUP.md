# Historical log cleanup inventory

Converted all 32 tracked process captures to allowlisted Markdown summaries.
27 captures contained a legacy identity or a personal home path:

| Replaced capture | Filtered summary | Identity/path found |
| --- | --- | --- |
| `docs/audits/2026-12-31-gate5/build-macos.log` | `docs/audits/2026-12-31-gate5/build-macos.md` | yes |
| `docs/audits/2026-12-31-gate5/checks.log` | `docs/audits/2026-12-31-gate5/checks.md` | no |
| `docs/audits/2026-12-31-gate5/green-extended.log` | `docs/audits/2026-12-31-gate5/green-extended.md` | yes |
| `docs/audits/2026-12-31-gate5/green-targeted.log` | `docs/audits/2026-12-31-gate5/green-targeted.md` | yes |
| `docs/audits/2026-12-31-gate5/green-ui.log` | `docs/audits/2026-12-31-gate5/green-ui.md` | no |
| `docs/audits/2026-12-31-gate5/red-audit-merge.log` | `docs/audits/2026-12-31-gate5/red-audit-merge.md` | yes |
| `docs/audits/2026-12-31-gate5/red-audit-multiplicity.log` | `docs/audits/2026-12-31-gate5/red-audit-multiplicity.md` | yes |
| `docs/audits/2026-12-31-gate5/red-cache.log` | `docs/audits/2026-12-31-gate5/red-cache.md` | yes |
| `docs/audits/2026-12-31-gate5/red-core.log` | `docs/audits/2026-12-31-gate5/red-core.md` | yes |
| `docs/audits/2026-12-31-gate5/workspace-before-audit-merge.log` | `docs/audits/2026-12-31-gate5/workspace-before-audit-merge.md` | yes |
| `docs/audits/2026-12-31-gate5/workspace-initial.log` | `docs/audits/2026-12-31-gate5/workspace-initial.md` | yes |
| `docs/audits/2026-12-31-gate5/workspace.log` | `docs/audits/2026-12-31-gate5/workspace.md` | yes |
| `docs/audits/2026-12-31-noon/build-macos.log` | `docs/audits/2026-12-31-noon/build-macos.md` | yes |
| `docs/audits/2026-12-31-noon/green-targeted.log` | `docs/audits/2026-12-31-noon/green-targeted.md` | yes |
| `docs/audits/2026-12-31-noon/green-ui.log` | `docs/audits/2026-12-31-noon/green-ui.md` | no |
| `docs/audits/2026-12-31-noon/red-compatibility.log` | `docs/audits/2026-12-31-noon/red-compatibility.md` | yes |
| `docs/audits/2026-12-31-noon/red-ui-disconnect.log` | `docs/audits/2026-12-31-noon/red-ui-disconnect.md` | yes |
| `docs/audits/2026-12-31-noon/red-ui.log` | `docs/audits/2026-12-31-noon/red-ui.md` | yes |
| `docs/audits/2026-12-31-noon/red.log` | `docs/audits/2026-12-31-noon/red.md` | yes |
| `docs/audits/2026-12-31-noon/workspace-initial.log` | `docs/audits/2026-12-31-noon/workspace-initial.md` | yes |
| `docs/audits/2026-12-31-noon/workspace.log` | `docs/audits/2026-12-31-noon/workspace.md` | yes |
| `docs/audits/2026-12-31-supplier/build-macos.log` | `docs/audits/2026-12-31-supplier/build-macos.md` | yes |
| `docs/audits/2026-12-31-supplier/checks.log` | `docs/audits/2026-12-31-supplier/checks.md` | no |
| `docs/audits/2026-12-31-supplier/green-targeted.log` | `docs/audits/2026-12-31-supplier/green-targeted.md` | yes |
| `docs/audits/2026-12-31-supplier/green-ui.log` | `docs/audits/2026-12-31-supplier/green-ui.md` | no |
| `docs/audits/2026-12-31-supplier/red-core.log` | `docs/audits/2026-12-31-supplier/red-core.md` | yes |
| `docs/audits/2026-12-31-supplier/red-opening.log` | `docs/audits/2026-12-31-supplier/red-opening.md` | yes |
| `docs/audits/2026-12-31-supplier/red-period.log` | `docs/audits/2026-12-31-supplier/red-period.md` | yes |
| `docs/audits/2026-12-31-supplier/red-ui.log` | `docs/audits/2026-12-31-supplier/red-ui.md` | yes |
| `docs/audits/2026-12-31-supplier/red-upgrade.log` | `docs/audits/2026-12-31-supplier/red-upgrade.md` | yes |
| `docs/audits/2026-12-31-supplier/workspace-initial.log` | `docs/audits/2026-12-31-supplier/workspace-initial.md` | yes |
| `docs/audits/2026-12-31-supplier/workspace.log` | `docs/audits/2026-12-31-supplier/workspace.md` | yes |

The ten affected Gate 5 captures and all seventeen affected captures in the
two preceding audit groups are covered. Five additional raw captures were
converted as well, so no tracked raw log remains. Historical reports now link
to the filtered summaries. This is a new commit; history is not rewritten.

Result lines are selected by fixed full-line numeric patterns. Stack traces,
process command lines, compiler paths, personal names, environment values,
tokens and machine addresses are not copied. The originals remain in prior
Git history; this cleanup removes them from the new branch tip only.
