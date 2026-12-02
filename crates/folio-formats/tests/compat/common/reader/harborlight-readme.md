---
title: Harborlight operator guide
author:
  - Dana Whitfield
  - Ravi Okonkwo
date: 2026-11-30
keywords: [logging, "edge devices", shipping]
summary: |
  A *short* guide for people who run Harborlight on
  small ARM boards.
---

# Harborlight

Harborlight is a small daemon that tails local log files, batches them,
and ships them to a collector over HTTPS. It's designed for devices that
lose connectivity often: batches are written to disk first, so nothing is
lost when the uplink drops.

> **Status:** beta. The on-disk spool format may still change between
> minor releases; read the [changelog][changes] before upgrading.

## Installation

Pre-built binaries are published for each release. On Debian-based
systems:

```sh
curl -LO https://downloads.example.net/harborlight/harborlight_0.9.2_arm64.deb
sudo dpkg -i harborlight_0.9.2_arm64.deb
```

To build from source you need a recent stable toolchain:

    git clone https://git.example.net/harborlight.git
    cd harborlight
    make release

The binary ends up in `target/release/harborlight`.

## Configuration

Harborlight reads `/etc/harborlight/config.toml` at start-up. A minimal
file looks like this:

```toml
[collector]
url = "https://logs.example.net/ingest"
token_file = "/etc/harborlight/token"

[[source]]
path = "/var/log/app/*.log"
```

| Option        | Default | Meaning                                   |
|:--------------|:-------:|------------------------------------------:|
| `batch_bytes` | 65536   | Flush a batch once it reaches this size   |
| `interval`    | 10s     | Flush at least this often                 |
| `spool_dir`   | —       | Where unsent batches wait (`a\|b` paths ok) |

Settings can also be overridden with environment variables, e.g.
`HARBORLIGHT_INTERVAL=30s`.[^env]

[^env]: Environment variables win over the file. Unknown variables are
    ignored, but a warning is logged once at start-up.

## Operating notes

1. Check the service status:

   ```sh
   systemctl status harborlight
   ```

2. Watch the spool directory. If it keeps growing, the collector is
   unreachable or rejecting batches.

3. Rotate the token **before** it expires --- the daemon re-reads the
   token file on `SIGHUP`, so no restart is needed.

Common problems:

- *Batches are rejected with 413*: lower `batch_bytes`.
- *Clock skew warnings*: install an NTP client; the collector rejects
  timestamps more than 5 minutes off.
  - On boards without an RTC, also enable `fake-hwclock`.
- Anything else: open an issue at https://git.example.net/harborlight/issues
  or mail <support@example.net>.

### Release checklist

- [x] Update the version in `Cargo.toml`
- [x] Regenerate the man page
- [ ] Tag the release & push
- [ ] Announce on the mailing list

<!-- The checklist above is copied into every release issue. -->

<details>
<summary>Why not use syslog forwarding?</summary>

Syslog forwarding drops messages while the network is down. Harborlight
spools them instead.

</details>

***

Harborlight is released under the Apache License 2.0.\
Copyright &copy; 2026 the Harborlight authors.

[changes]: https://git.example.net/harborlight/CHANGELOG.md "Release notes"
