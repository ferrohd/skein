# ADR-071 Dedicated SSH login, no root login

- **Status:** Accepted
- **Date:** 2026-12-18
- **Amends / supersedes:** — (details 07 §4 `ssh.*`)
- **Issue / PR:** #14 / #145

## Decision
SSH access to a node uses one dedicated account, `skein.ssh.user` (default `admin`):
- key-only (`PasswordAuthentication = no`, `KbdInteractiveAuthentication = no`), keys from `skein.ssh.authorizedKeys`;
- the only account allowed by sshd (`AllowUsers`); `PermitRootLogin = no`;
- member of `wheel` with passwordless sudo, because the account has no password.

## Why
Owner decision during S1.01 review: a named login keeps root off the network and makes admin actions attributable
in the journal (sudo logs), at no cost for a single-operator radio.

## Rejected alternatives
- Root login with keys only (`prohibit-password`): first draft of S1.01; exposes root directly over SSH.
- Dedicated user with a sudo password: needs a password stored on the node, against the key-only design.

## Consequences
- 07 §4 lists `ssh.user`. The image work (S8.03, immutable `/etc`, `/persist`) must keep the account's home and
  authorised keys working on a read-only root.
- Debug procedures and bring-up checklists (S10) log in as `admin` and use `sudo`.
