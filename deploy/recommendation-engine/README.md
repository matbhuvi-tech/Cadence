# Experimental Linux Recommendation Engine

This is a headless **core-service preview** for Linux x86-64 and is not yet a
supported TrueNAS release. Run it on a machine separate from the Playback Engine:
co-located playback isolation, GPU and acoustic packs have not been validated.
The image never mounts the music library. Audio extraction is disabled.
The bootstrap marks this deployment as `separate_host`; the engine rejects a
configured co-located mode. It cannot automatically detect that two engines
share a host, so the administrator must honor this restriction.

The bootstrap requires a private host IPv4 address, a CPU mask that excludes
CPUs 0 and 1 and the playback core, and exact client origins. Host networking
allows the service to bind that address directly; restrict TCP 8443 to trusted
clients with the host firewall. The setup dashboard is not exposed.

On the Linux host, create an empty data directory owned by UID/GID 10001 and set
`CADENCE_RECOMMENDATION_DATA` to its absolute path. From this directory:

```sh
docker compose build
docker compose run --rm --no-deps --entrypoint python recommendation \
  bootstrap_linux.py --data-dir /data --host 192.168.1.42 --mask 0xc \
  --origin https://tauri.localhost --origin https://localhost
docker compose up -d
```

Use the real host address and a mask contained in the CPUs allowed to the
container. The bootstrap prints separate query and ingest credentials once; save
them securely. It refuses to overwrite existing credentials or certificates.
Trust `/data/certs/server.pem` on clients and configure the Playback Engine's
`CADENCE_REC_URL`, `CADENCE_REC_INGEST_TOKEN`, and `CADENCE_REC_CERT` as usual.

Enter the query token under Recommendation Engine settings on Desktop and on each
Mobile Remote device. It is stored in the device's application/browser storage
and scoped to the configured engine address. On Desktop, trust the engine's
certificate in the operating system trust store before connecting. Android's
existing first-use connection pins the first certificate it sees; perform first
pairing only on a trusted network.
Do not disable query authentication or expose the service to untrusted networks.
Co-located playback isolation remains unfinished.

## Optional CPU voice model

On the separate recommendation host, and only when playback does not share its
resources, install the pinned voice model from the local console. The download
is several GB and requires internet access and sufficient free disk space.

```sh
docker compose run --rm --no-deps --entrypoint python recommendation \
  manage_headless_models.py --data-dir /data install-cpu-voice
docker compose restart recommendation
```

The engine reads the model locally after installation. CPU performance and
voice quality must be validated on the intended hardware.

## Experimental NVIDIA GPU and acoustic models

On a **separate recommendation host**, first build the core image, then build
`Dockerfile.cuda` with image tag `cadence-recommendation:cuda-local` and the same
`recommendation` build context. This optional image installs CUDA, PyTorch and
native Linux Essentia dependencies; its build and GPU runtime have not yet been
validated on Linux or TrueNAS. NVIDIA container GPU access is required.

The combined Compose configuration uses `compose.yml` and `compose.cuda.yml`.
Run the local console manager with both files and `--entrypoint python` to invoke
`manage_headless_models.py --data-dir /data install-cuda-voice` or
`install-cuda-acoustic`. Acoustic installation checks CUDA availability, caches
MERT and CLAP, verifies the Essentia classifier checksum, and only then enables
the worker in configuration. Restart with both Compose files to start it. Audio
export from the Playback Engine remains independently opt-in. Downloads require
internet access and substantial storage; co-located operation remains unsupported.

Ollama installation and the TrueNAS GPU app configuration are not yet included.

## TrueNAS SCALE custom app preview

The included `truenas-custom-app.yml` is a template for the TrueNAS SCALE
[custom app YAML workflow](https://www.truenas.com/docs/scale/apps/installcustomappscreens/).
It has not been tested on a TrueNAS system. Use it only on a TrueNAS host
separate from the Playback Engine until co-located isolation is implemented.

1. Build `cadence-recommendation:local` from this source using the Dockerfile
   and the `recommendation` directory as build context.
2. Create a dedicated host-path dataset owned by UID/GID 10001. Bootstrap it
   with the image's `bootstrap_linux.py` from the host console, mounting that
   dataset at `/data` and supplying its real LAN IPv4 address and allowed CPUs.
3. Replace `/mnt/POOL/cadence-recommendation` in the template with that dataset
   path and use the TrueNAS **Install via YAML** custom app flow. Confirm the
   locally built image is visible to the Apps runtime and that TCP 8443 is free.
4. Configure credentials, certificate trust and Playback Engine sync as above.

There is no published image or upgrade mechanism for this template yet. Back up
the dataset, including the private key, separately from the image.
