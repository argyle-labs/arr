<p align="center">
  <img src="assets/icon-256.png" width="120" alt="readarr" />
</p>

# readarr

Readarr automates finding, organizing, and managing **ebooks and audiobooks**.

A first-party [orca](https://github.com/argyle-labs/orca) plugin (service-backend) — one cdylib in the [`arr`](../../README.md) workspace.

> **Legacy:** upstream Readarr development has been discontinued (the Servarr project is archived). The LinuxServer image and existing installs keep working; this plugin speaks the standard Servarr `/api/v1` surface. See [readarr.md](docs/readarr.md).

This repo is **self-contained** — the compose below runs readarr **by hand, without orca**.

---

## Run it without orca

### Docker Compose

```yaml
# compose.yml
services:
  readarr:
    image: lscr.io/linuxserver/readarr:develop
    container_name: readarr
    restart: unless-stopped
    environment:
      - PUID=1000
      - PGID=1000
      - TZ=Etc/UTC
    ports:
      - "8787:8787/tcp"          # web UI
    volumes:
      - ./config:/config          # database + settings (state)
      - /mnt/media:/data/media    # media library (shared)
      - /mnt/downloads:/data/downloads  # completed downloads (shared)
```

```sh
docker compose up -d
```

Root folders: `/data/media/books` (ebooks) and `/data/media/audiobooks`.

### Other runtimes

**Podman** — the compose above works with `podman compose up -d`.

**LXC / VM** — run the same image via Docker/Podman inside the guest. Mount the shared media/downloads storage into the guest.

**Unraid** — add from *Community Applications* (LinuxServer `readarr` template); point `/config` at `/mnt/user/appdata/readarr` and the media/downloads mounts at your shares.

### Dependencies

- A client of your choice — your configured client.
- Content sources — added once in [`prowlarr`](../prowlarr/README.md), which syncs them to Readarr.

### Ports & data

| | |
|---|---|
| Default port | `8787` |
| Image | `lscr.io/linuxserver/readarr` (`develop`) |
| State | the `/config` volume (SQLite db + settings) |
| Upstream | archived — <https://github.com/Readarr/Readarr> |
| Operator notes | [readarr.md](docs/readarr.md) |

### Backup & restore

- **Backup:** *System → Backup* in the UI writes a restorable `.zip`; back that up, or just copy the `/config` volume (stop the container first for a clean copy).
- **Restore:** put the `/config` volume back and start the container, or *System → Backup → Restore* a `.zip`.

> With orca this is **`service.backup` / `service.restore`** — location-agnostic (docker / podman / lxc / vm), one command regardless of where readarr runs.

## With orca

The plugin registers **no operations of its own** — it implements orca's generic seams, so it appears in the same `service`, `diagnostics` and `media` surfaces as every other app:

- **`service`** — deploy / backup / restore / configure of the readarr instance itself.
- **`diagnostics`** — `diagnose` reports health issues, unreachable instances, stuck downloads (warning/error or import-pending past 6h), delay profiles that grab torrents before usenet, and download-category collisions between instances. Indexer health issues carry the `test-indexers::<endpoint>` repair (re-test every indexer, clearing stale backoff).
- **`media`** — the `ebooks` facet (`downloaded_by`): `list` (monitored titles across every instance), `search` (upstream lookup), `units` (this app's view keyed by external ids, merged with the servers' views).

Endpoints (name, routes, API key as a secret reference) are typed config that orca reconciles into the plugin's endpoint table; there are no endpoint CRUD operations.

## Layout

- `src/lib.rs` — one `arr_app!` line: the endpoint table and the `APP` value the seams are built from.
- `src/main.rs` — serves `APP` through `arr_base::serve`.
- `docs/` — standalone operator notes.
- `assets/` — plugin icon.
