# Subspec 07: unkernel Integration — Browser-Native Linux Control Surface

**Status**: Spec
**Parent**: [specs/SPEC.md](../SPEC.md) §6 (Container & Remote Access)
**Date**: 2026-11-26
**Depends on**: Subspec 06 (Container & Remote Access), unkernel v0.x SDK

---

## Goal

Replace the RustDesk + Podman remote-access stack with **unkernel** — a real Linux kernel compiled to WebAssembly — as chitin's browser-native control surface. Any device with a browser gets an interactive Linux shell on the target node, with host filesystem mounts and vsock IPC to the compositor, zero installation required.

## Why This Replaces Subspec 06's Remote Stack

Subspec 06's architecture requires:
- Podman container with GPU passthrough (`--device /dev/dri`)
- RustDesk client running inside the container
- Self-hosted hbbs/hbbr relay servers
- uinput device for remote input injection
- TLS/SSH key management for remote access

The unkernel approach eliminates all of that for **management and control**:

| Concern | Subspec 06 (Podman+RustDesk) | unkernel |
|---------|------------------------------|----------|
| Remote shell | RustDesk VNC-style capture | Real Linux pty in browser tab |
| File access | SCP/SSH or shared volume | `vm.mount("/mnt/host", nodeFs("."))` — 9p over vsock |
| Input injection | uinput device (needs kernel module) | `vm.evdev.key/button/move()` — direct to guest |
| Deployment | Podman image + RustDesk server | Single JS bundle (`npm install unkernel`) |
| Auth | SSH keys or RustDesk password | Whatever auth the web page has |
| Latency | VNC encoding/decoding overhead | ~70µs syscall, frames via `vm.frame()` |
| Mobile | RustDesk mobile app | Any browser (Chrome, Safari, Firefox) |

**Critical distinction**: unkernel does NOT replace chitin's GPU rendering. The compositor still runs natively on the host with real wgpu/Vulkan/DRM access. unkernel is the **control plane**, not the data plane.

## Architecture

```
┌─────────────────────────────────────────────────────────────┐
│  Browser (any device: desktop, phone, tablet)                │
│  ┌───────────────────────────────────────────────────────┐  │
│  │  chitin-web-console.html                               │  │
│  │  ┌─────────────────────────────────────────────────┐  │  │
│  │  │  unkernel.wasm (Linux 7.x kernel, real MMU)      │  │  │
│  │  │  ┌───────────────────────────────────────────┐  │  │  │
│  │  │  │  Alpine Linux 3.24 (aarch64 via kwemu)     │  │  │  │
│  │  │  │  ┌─────────┐  ┌──────────┐  ┌──────────┐  │  │  │  │
│  │  │  │  │ shell   │  │ ssh      │  │ chitin-  │  │  │  │  │
│  │  │  │  │ (pty)   │  │ client   │  │ cli      │  │  │  │  │
│  │  │  │  └────┬────┘  └────┬─────┘  └────┬─────┘  │  │  │  │
│  │  │  │       │            │              │        │  │  │  │
│  │  │  │  /mnt/host ←── 9p/vsock ──── host FS        │  │  │  │
│  │  │  │  vsock:5000 ←── IPC ─────── chitin RPC      │  │  │  │
│  │  │  └───────────────────────────────────────────┘  │  │  │
│  │  └─────────────────────────────────────────────────┘  │  │
│  │  Controls: resize, display toggle, file upload         │  │
│  └───────────────────────────────────────────────────────┘  │
└─────────────────────────────────────────────────────────────┘
                              │ HTTPS (or LAN HTTP)
                              ▼
┌─────────────────────────────────────────────────────────────┐
│  Host Node (where chitin runs)                               │
│  ┌──────────────┐    ┌──────────────────────────────────┐   │
│  │ Static file  │    │  chitin-compositor (native x86_64)│   │
│  │ server       │◄──►│  wgpu/Vulkan/DRM, real GPU        │   │
│  │ (or any web  │    │  ┌────────────────────────────┐  │   │
│  │  server)     │    │  │ vsock listener :5000       │  │   │
│  │              │    │  │ - window management        │  │   │
│  │              │    │  │ - session control          │  │   │
│  │              │    │  │ - log streaming            │  │   │
│  │              │    │  └────────────────────────────┘  │   │
│  └──────────────┘    └──────────────────────────────────┘   │
└─────────────────────────────────────────────────────────────┘
```

### Key Design Decisions

#### 1. unkernel as control plane, not execution plane

Chitin is x86_64 Rust using wgpu/Vulkan/DRM — none of which work in WASM. unkernel runs **aarch64 Linux user programs** via kwemu emulation. We do NOT try to run the compositor inside unkernel.

Instead:
- **Compositor**: native x86_64 on host, real GPU access
- **Control surface**: unkernel in browser, aarch64 Alpine Linux with shell + tools
- **IPC**: vsock byte streams between unkernel guest and chitin's control endpoint

#### 2. Network backends

unkernel supports pluggable network backends:

```js
// Node.js (development / headless management)
await createKernel({ net: directBackend() });  // host sockets directly

// Browser (production remote access)
await createKernel({ net: wispBackend(DEFAULT_WISP_SERVERS) });  // Wisp proxy
```

For the browser console:
- **Development**: `directBackend()` when running on Node (SSH into fleet nodes from unkernel shell)
- **Production**: The web console page is served from the target node itself. SSH/Tailscale access to OTHER fleet nodes goes through the host's network stack via `wispBackend` or a custom backend that proxies through the host.

#### 3. Host filesystem mounting

```js
const vm = await createKernel({
  distro: await fetchDistro("alpine"),
  mounts: {
    "/mnt/host": nodeFs("/"),                    // read-only view of host FS
    "/mnt/chitin": nodeFs("/home/crombo/projects/active/chitin"),
    "/tmp/work": new MemoryFs(),                 // scratch space
  },
});
```

This gives the remote operator:
- Read access to logs: `cat /mnt/host/var/log/chitin/compositor.log`
- Config editing (with care): `vi /mnt/chitin/config.toml` → changes appear on host within 1 second
- File upload/download via 9p

**Security**: Mounts are read-only by default. Write access is opt-in per mount point and should be gated by the web console's auth layer.

#### 4. vsock IPC to chitin control endpoint

Chitin exposes a JSON-RPC control endpoint over vsock (not TCP, not Unix socket — vsock works between unkernel guest and host without network configuration):

```js
// In the browser console:
const listener = vm.vsock.listen(5000);
// Guest program connects: `echo '{"method":"list_windows"}' | kwbox vsock connect 5000`
const conn = await listener.accept();
```

```rust
// In chitin-compositor (new crate: chitin-vsock-ctl):
use tokio_vsock::VsockListener;

async fn start_vsock_control(cid: u32, port: u32) {
    let listener = VsockListener::bind(cid, port).await?;
    while let Ok((stream, _)) = listener.accept().await {
        handle_rpc_request(stream).await;
    }
}
```

**Control API surface** (JSON-RPC over vsock):
- `list_windows` → window list with titles, states, positions
- `focus_window(id)` → bring window to front
- `close_window(id)` → close a window
- `get_logs(lines)` → tail compositor logs
- `screenshot()` → return current frame as PNG (uses existing wgpu texture)
- `set_output_config(w, h, hz)` → reconfigure virtual output
- `restart_shell()` → restart the chitin-shell process

#### 5. Display capture without RustDesk

unkernel has built-in display support:

```js
const vm = await createKernel({
  display: { width: 1920, height: 1080 },  // guest gets /dev/fb0
});

// Capture frames from the guest's framebuffer
setInterval(() => {
  const frame = vm.frame();  // RGBA data or null
  if (frame) {
    ctx.putImageData(new ImageData(frame.data, frame.width, frame.height), 0, 0);
  }
}, 16);  // 60fps
```

**But this is for the GUEST's display**, not the host compositor. For capturing chitin's actual output:

Option A (preferred): **chitin-vsock-ctl `screenshot()`** — compositor renders its current frame to a texture, encodes as PNG/WebP, sends over vsock. Lower latency than VNC since it's on-demand and uses hardware encoding if available.

Option B: **Virtual output + framebuffer readback** — chitin renders to an offscreen texture (already in Subspec 06), the web console polls for frames via a WebSocket endpoint that reads the texture directly.

Option C (long-term): **WebGPU remote rendering** — chitin exposes its wgpu command buffers over a stream. This is research-grade and not needed now.

#### 6. Input from browser to compositor

```js
// Keyboard
addEventListener("keydown", (e) => {
  const key = domCodeToLinux(e.code);
  if (key && vm.evdev.keyboardOpen) {
    vm.evdev.key(key, true);  // send to guest's evdev
  }
});

// Mouse
addEventListener("pointermove", (e) => {
  vm.evdev.move(e.movementX, e.movementY);
});
```

These go to the **guest's** input devices. To control the **host compositor**, we route through vsock:

```js
// Custom IPC message type over vsock:5000
await sendVsock({ method: "input", params: { type: "key", code: 97, down: true } });
```

Chitin's control endpoint injects these as synthetic Wayland events (same mechanism as Subspec 06's uinput approach, but protocol-level instead of device-level — simpler in WASM context).

## Implementation Plan

### Phase 7a: Web Console Prototype (2 weeks)

**Goal**: Browser tab with a working Linux shell on the target node.

1. **Static web page** (`chitin-web-console.html`):
   - Served from chitin-compositor's HTTP endpoint (new minimal HTTP server in `chitin-server` crate)
   - Loads `unkernel` SDK from CDN or local bundle
   - Renders terminal output to DOM
   - Handles keyboard input → `vm.write()`

2. **Node.js development mode** (`chitin-web-console --dev`):
   - Runs on Node.js with `directBackend()` networking
   - Can SSH into fleet nodes from within unkernel
   - Mounts local directories for testing
   - No browser needed for development

3. **Acceptance criteria**:
   - [ ] Open `http://node:8090/console` in browser → see Alpine Linux prompt
   - [ ] Type commands, see output (pty sessions work)
   - [ ] `ls /mnt/host` shows host filesystem
   - [ ] Works on Chrome, Firefox, Safari (desktop)
   - [ ] Boot time < 3 seconds after page load

### Phase 7b: vsock Control Channel (2 weeks)

**Goal**: Browser console can control the compositor.

1. **chitin-vsock-ctl crate** ✅ DONE (commit `10e8ffe`):
   - New crate in workspace: `crates/chitin-vsock-ctl`
   - JSON-RPC 2.0 protocol (newline-delimited) over Unix socket (dev) / vsock (prod)
   - ControlHandler trait + dispatch for all control methods
   - Methods: list_windows, focus_window, close_window, get_logs, screenshot, set_output_config, restart_shell, inject_input
   - 8 unit tests passing

2. **Compositor integration** ✅ DONE (commit `693bb6f`):
   - Control functions for all RPC methods operating on live `ChitinState`
   - `ControlEndpoint` Unix socket listener wired into compositor event loop
   - Non-blocking poll check each iteration; disabled via `CHITIN_DISABLE_CONTROL`
   - AF_VSOCK transport bridge (CID 3) deferred to Phase 7c

3. **Web console UI** ✅ DONE (commit `3b9113c`):
   - Window list sidebar (from `list_windows`) with refresh button
   - Screenshot tab (from `screenshot()`) with PNG display
   - Log viewer (from `get_logs()`) with level filter
   - Focus/close window buttons on each window entry

4. **Acceptance criteria**:
   - [x] Web console shows list of open windows
   - [x] Clicking a window focuses it in the compositor
   - [x] Screenshot button displays current desktop
   - [x] Log viewer tails compositor logs in real-time

### Phase 7c: Mobile + Auth (2 weeks)

**Goal**: Secure remote access from any device.

1. **Authentication** ✅ DONE:
   - Web console requires login before booting unkernel ✅
   - Token-based auth (JWT) served by web-console server ✅
   - Tokens generated via `node chitin-token.js --user X --expiry 1h` ✅
   - Users configured via CHITIN_USERS env var ("user1:pass1,user2:pass2") ✅

2. **Mobile optimization** ⏳ IN PROGRESS:
   - Responsive UI (terminal + controls stack vertically) ✅ (media queries for ≤768px)
   - Touch input handling for pointer events ⚠️ Partial (touch-friendly tap targets, no desktop touch yet)
   - Reduced frame rate option (15fps instead of 60fps) to save battery ⏳ PENDING

3. **Acceptance criteria**:
   - [x] Login required before console access
   - [ ] Works on iPhone Safari and Android Chrome (needs real device testing)
   - [x] Token expiry enforced (JWT exp claim, configurable via CHITIN_JWT_EXPIRY)
   - [x] 401/403 responses for invalid tokens

### Phase 7d: Fleet Management (ongoing)

**Goal**: Manage multiple nodes from a single console.

1. **Fleet dashboard**:
   - List of all registered nodes (integrates with riod fleet coordination)
   - Click node → boot unkernel for that node
   - Cross-node operations: `ssh node2` from within unkernel shell

2. **Integration with riod**:
   - Console shows resource usage (CPU, GPU, RAM) from riod's status API
   - Can trigger dream cycles or check allocations from the shell

## Relationship to Existing Subspec 06

Subspec 06 is **not replaced** — it's **augmented**:

| Subspec 06 | Status with unkernel |
|------------|---------------------|
| Headless mode (virtual output) | Still needed — provides the framebuffer for screenshots |
| Containerization (Podman) | Still useful for GPU passthrough on headless nodes; unkernel is the remote ACCESS method, not the runtime |
| RustDesk | **Deprecated** for management use cases; keep only if VNC-style full-desktop streaming is needed for non-technical users |
| uinput input injection | Replaced by protocol-level injection via vsock (simpler, no kernel module needed) |

**Decision**: Subspec 06 Phases 6a and 6b remain. Phase 6c (RustDesk remote access) is replaced by this subspec's web console.

## Licensing

- **unkernel SDK**: MIT licensed (`LICENSE-MIT` in repo). The kernel itself is GPL-2.0 (Linux), but we're linking to the pre-built `unkernel.wasm`, not distributing modified kernel source. Standard Linux-in-a-box licensing applies.
- **chitin-web-console**: Our code, MIT/Apache-2.0 dual-licensed like the rest of chitin.
- **No closed-source components** in the unkernel stack (confirmed from README: "no closed engine or license key behind it").

## Risks & Mitigations

| Risk | Likelihood | Impact | Mitigation |
|------|-----------|--------|------------|
| unkernel is young (166 commits in 2 weeks) | High | Medium | Pin SDK version; treat as prototype until v1.0; fallback to RustDesk if needed |
| aarch64 emulation slower than native for CPU-heavy ops | Certain | Low | Control plane workloads are I/O-bound (shell, SSH, file ops), not CPU-bound. 70µs syscall is fine. |
| Browser WASM memory limits | Medium | Medium | unkernel boots Alpine in 48 MiB guest memory; well within browser limits. Large file operations use streaming, not loading into RAM. |
| Security: web console exposes node to internet | Low (LAN-only initially) | High | Start LAN-only; add TLS + auth before any external exposure. Tailscale integration for remote access without opening ports. |
| vsock support in browsers | Uncertain | Medium | unkernel implements vsock over its own IPC (not Linux vsock syscall) — it's a userspace byte stream between host JS and guest kernel. No kernel support needed. |

## Open Questions

1. **GPU access from unkernel**: Can we pass `/dev/dri` into the unkernel guest for GPU-accelerated workloads? Currently unkernel is CPU-only (wasm can't do direct GPU DMA). For chitin's use case this doesn't matter — the compositor runs natively on the host.

2. **Persistent state**: Should the web console's unkernel instance have a persistent disk (IndexedDB)? Useful for keeping SSH keys, bash history, installed packages across sessions. `openDataDisk()` supports this.

3. **Multi-user**: Can multiple operators connect to the same node simultaneously? Each gets their own unkernel instance (separate browser tab) with its own pty sessions. vsock control API needs to handle concurrent connections.

4. **Integration with chitin-shell**: Should the web console be able to launch applications in chitin-shell from within unkernel? e.g., `chitin-cli open --app firefox` over vsock → opens Firefox in the native compositor session.

## Related Specs

- [Subspec 06: Container & Remote Access](./06-container-remote.md) — GPU passthrough, headless mode (still valid)
- [Subspec 04: Shell Integration](./04-shell-integration.md) — window management API that vsock control exposes
- [riod FLEET_COORDINATION_SPEC](../../riod/specs/FLEET_COORDINATION_SPEC.md) — fleet state for the dashboard
