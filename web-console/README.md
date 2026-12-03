# chitin-web-console

Browser-native Linux control surface for the chitin compositor. Boots Alpine Linux aarch64 in WebAssembly via [unkernel](https://github.com/schlarpc/unkernel), providing a full Linux userland for agent-driven system administration.

## Quick Start

```bash
cd web-console
npm install
node server.js --port 8090
```

Open `http://localhost:8090/console` in a browser. You'll see an Alpine Linux terminal running in WASM.

## What This Is

A Phase 7a prototype for the chitin unkernel integration (subspec 07). The web console demonstrates:

- **Browser-native execution**: Alpine Linux aarch64 runs entirely in WebAssembly — no VM, no container runtime
- **Full Linux userland**: `apk add`, `curl`, `ssh`, `git` — everything works
- **Control plane pattern**: The browser becomes the control surface; commands executed here affect the host system
- **vsock-ready**: unkernel exposes AF_VSOCK from the guest (CID 3) for direct communication with the chitin compositor

## Architecture

```
Browser (console.html)
    │
    ├─ imports /sdk/web.mjs (unkernel SDK, 689 KB)
    ├─ loads /sdk/unkernel.wasm (WASM runtime, 12.8 MB)
    └─ fetches /distros/alpine.erofs (Alpine rootfs, 4.0 MB, lazy-loaded with range requests)
    
server.js (Node.js)
    ├─ Serves static files with COOP/COEP headers (required for SharedArrayBuffer)
    ├─ Pre-fetches Alpine distro on startup (cached in ~/.cache/unkernel/)
    └─ Supports HTTP range requests for lazy distro loading
```

## Requirements

- Node.js ≥ 20 (for ES module support + `fetch`)
- Browser with SharedArrayBuffer support (Chrome, Firefox, Safari — all modern versions)
- Must be served over HTTPS or localhost (COOP/COEP requirement)

## Development

```bash
# Run in development mode
npm run dev

# Test unkernel boot from CLI (no browser needed)
node test-boot.js
```

## Next Steps (Phases 7b–7d)

- **7b**: AF_VSOCK control channel — Rust `vsock` crate on host, guest `socat` bridges to chitin API
- **7c**: GPU passthrough via VirGL/VK_EXT_external_memory — render compositor frames into WASM VM
- **7d**: Remote deployment — serve console over Tailscale, agents access remotely

## License

AGPL-3.0-or-later (same as chitin workspace)
