# Skein

Skein is an open-source MANET (mobile ad-hoc network) radio: a self-forming, self-healing mesh that carries
push-to-talk voice, video and situational awareness (ATAK/iTAK) for teams of 10–50 nodes on foot, in vehicles and
on elevated relays. It is inspired by the Persistent Systems MPU5, built from commercial off-the-shelf parts and fully
open.

- **Radio:** one dual-band Wi-Fi 6 card per node, 802.11s on 2.4 GHz and 5 GHz, bonded by batman-adv.
- **Platform:** TI AM67A compute module, immutable NixOS image, services in Rust.
- **Status:** planning complete; implementation starting (software first, in simulation).

## Documentation

The plan is in [`docs/plan/`](docs/plan/README.md). Start with its README, then `01-scope-requirements.md`,
`03-architecture.md` and the execution plan [`12-execution.md`](docs/plan/12-execution.md).

## Licences

| Part | Licence |
|---|---|
| Software | [AGPL-3.0-or-later](LICENSE) |
| Kernel-related code (modules, device trees, patches) | GPL-2.0-only |
| Hardware designs | CERN-OHL-S-2.0 |
| Documentation | [CC-BY-SA-4.0](LICENSES/CC-BY-SA-4.0.txt) |

Licensing follows the [REUSE](https://reuse.software) specification (see `REUSE.toml` and SPDX headers). Licence
texts are added to `LICENSES/` together with the first file that uses them.
