import http from "node:http";
import { readFileSync, existsSync, statSync } from "node:fs";
import net from "node:net";
import { join, extname } from "node:path";
import { fileURLToPath } from "node:url";
import { fetchDistro } from "unkernel";
import jwt from "jsonwebtoken";

const __dirname = fileURLToPath(new URL(".", import.meta.url));
const PORT = parseInt(process.argv[process.argv.indexOf("--port") + 1] || "8090");
// Loopback by default: exposure goes through `tailscale serve` (tailnet-only),
// never a direct LAN bind. Override with CHITIN_HOST only when intentional.
const HOST = process.env.CHITIN_HOST || "127.0.0.1";

// JWT configuration
const JWT_SECRET = process.env.CHITIN_JWT_SECRET || "chitin-dev-secret-change-in-production";
const JWT_EXPIRY = process.env.CHITIN_JWT_EXPIRY || "1h";

// Simple user database (username -> password)
// In production, this should come from a proper auth system
const USERS = {};
if (process.env.CHITIN_USERS) {
    // Format: "user1:pass1,user2:pass2"
    for (const pair of process.env.CHITIN_USERS.split(",")) {
        const [user, pass] = pair.split(":");
        if (user && pass) USERS[user.trim()] = pass.trim();
    }
}
// Default dev user if none configured
if (Object.keys(USERS).length === 0) {
    USERS["admin"] = "admin";
}

const MIME_TYPES = {
    ".html": "text/html",
    ".js": "application/javascript",
    ".mjs": "application/javascript",
    ".css": "text/css",
    ".wasm": "application/wasm",
    ".json": "application/json",
    ".erofs": "application/octet-stream",
};

// Headers required for SharedArrayBuffer (needed by unkernel in browser)
const ISOLATION_HEADERS = {
    "Cross-Origin-Opener-Policy": "same-origin",
    "Cross-Origin-Embedder-Policy": "require-corp",
    "Cross-Origin-Resource-Policy": "cross-origin",
};

function serveFile(res, filePath) {
    try {
        const stat = statSync(filePath);
        if (stat.isDirectory()) {
            res.writeHead(404, { ...ISOLATION_HEADERS });
            res.end("Not found");
            return;
        }
        const content = readFileSync(filePath);
        const ext = extname(filePath);
        res.writeHead(200, {
            ...ISOLATION_HEADERS,
            "Content-Type": MIME_TYPES[ext] || "application/octet-stream",
            "Content-Length": stat.size,
            "Cache-Control": ext === ".wasm" ? "public, max-age=86400" : "no-cache",
        });
        res.end(content);
    } catch (err) {
        res.writeHead(404, { ...ISOLATION_HEADERS, "Content-Type": "text/plain" });
        res.end("Not found: " + filePath);
    }
}

// Pre-fetch the Alpine distro on startup
let alpineDistroPath = null;

async function initDistro() {
    try {
        console.log("Fetching Alpine distro image...");
        const distro = await fetchDistro("alpine", {
            onProgress: (p) => {
                if (p.stage === "download" && p.total) {
                    const pct = Math.round((p.loaded / p.total) * 100);
                    process.stdout.write(`\rDownloading Alpine: ${pct}%`);
                } else if (p.stage === "done") {
                    console.log(`\nAlpine distro ready: ${p.cached ? "(cached)" : "(downloaded)"}`);
                }
            },
        });
        alpineDistroPath = distro;
        console.log(`Serving Alpine from: ${alpineDistroPath}`);
    } catch (err) {
        console.error(`Failed to fetch Alpine distro: ${err.message}`);
    }
}

function validateToken(req) {
    const authHeader = req.headers.authorization || "";
    const token = authHeader.startsWith("Bearer ") ? authHeader.slice(7) : null;
    if (!token) return null;
    try {
        return jwt.verify(token, JWT_SECRET);
    } catch (err) {
        return null;
    }
}

function requireAuth(req, res) {
    const user = validateToken(req);
    if (!user) {
        res.writeHead(401, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
        res.end(JSON.stringify({ error: "Unauthorized", message: "Missing or invalid token" }));
        return false;
    }
    return user;
}

const server = http.createServer(async (req, res) => {
    const url = new URL(req.url, `http://localhost:${PORT}`);
    const pathname = decodeURIComponent(url.pathname);

    // Main console page
    if (pathname === "/" || pathname === "/console") {
        serveFile(res, join(__dirname, "public", "console.html"));
        return;
    }

    // Serve unkernel SDK + WASM from node_modules (all files recursively)
    if (pathname.startsWith("/sdk/")) {
        const relPath = pathname.slice("/sdk/".length);
        serveFile(res, join(__dirname, "node_modules", "unkernel", "dist", relPath));
        return;
    }

    // Serve Alpine distro image with range request support
    if (pathname === "/distros/alpine.erofs") {
        if (!alpineDistroPath) {
            res.writeHead(503, { ...ISOLATION_HEADERS, "Content-Type": "text/plain" });
            res.end("Distro not ready yet");
            return;
        }
        
        const stat = statSync(alpineDistroPath);
        const range = req.headers.range;
        
        if (range) {
            const parts = range.replace(/bytes=/, "").split("-");
            const start = parseInt(parts[0], 10);
            const end = parts[1] ? parseInt(parts[1], 10) : stat.size - 1;
            const chunkSize = end - start + 1;
            
            res.writeHead(206, {
                ...ISOLATION_HEADERS,
                "Content-Range": `bytes ${start}-${end}/${stat.size}`,
                "Accept-Ranges": "bytes",
                "Content-Length": chunkSize,
                "Content-Type": "application/octet-stream",
            });
            
            const buf = readFileSync(alpineDistroPath);
            res.end(buf.subarray(start, end + 1));
        } else {
            res.writeHead(200, {
                ...ISOLATION_HEADERS,
                "Content-Length": stat.size,
                "Accept-Ranges": "bytes",
                "Content-Type": "application/octet-stream",
            });
            res.end(readFileSync(alpineDistroPath));
        }
        return;
    }

    // Login endpoint — validates credentials and returns a JWT
    if (pathname === "/api/login" && req.method === "POST") {
        let body = "";
        req.on("data", (chunk) => { body += chunk; });
        req.on("end", () => {
            try {
                const { username, password } = JSON.parse(body);
                if (!username || !password) {
                    res.writeHead(400, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
                    res.end(JSON.stringify({ error: "Bad request", message: "username and password required" }));
                    return;
                }
                if (USERS[username] !== password) {
                    res.writeHead(401, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
                    res.end(JSON.stringify({ error: "Unauthorized", message: "Invalid credentials" }));
                    return;
                }
                const token = jwt.sign({ sub: username }, JWT_SECRET, { expiresIn: JWT_EXPIRY });
                res.writeHead(200, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
                res.end(JSON.stringify({ token, expires_in: JWT_EXPIRY }));
            } catch (err) {
                res.writeHead(400, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
                res.end(JSON.stringify({ error: "Bad request", message: err.message }));
            }
        });
        return;
    }

    // JSON-RPC proxy to chitin compositor control endpoint (requires auth)
    if (pathname === "/api/rpc" && req.method === "POST") {
        const user = requireAuth(req, res);
        if (!user) return;
        let body = "";
        req.on("data", (chunk) => { body += chunk; });
        req.on("end", () => {
            const CONTROL_SOCKET = process.env.CHITIN_CONTROL_SOCKET || "/run/chitin/control.sock";
            
            const client = net.createConnection(CONTROL_SOCKET);
            let response = "";
            
            client.setTimeout(5000, () => {
                client.end();
                if (!responseSent) {
                    res.writeHead(504, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
                    res.end(JSON.stringify({ jsonrpc: "2.0", id: null, error: { code: -32000, message: "Timeout waiting for compositor response" } }));
                }
            });
            
            let responseSent = false;
            
            client.on("connect", () => {
                client.write(body + "\n");
            });
            
            client.on("data", (chunk) => {
                response += chunk.toString();
                // Try to parse complete JSON line
                const lines = response.split("\n").filter(l => l.trim());
                for (const line of lines) {
                    try {
                        const parsed = JSON.parse(line);
                        if (!responseSent) {
                            responseSent = true;
                            res.writeHead(200, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
                            res.end(JSON.stringify(parsed));
                        }
                        client.end();
                        return;
                    } catch (e) {
                        // Incomplete JSON, wait for more data
                    }
                }
            });
            
            client.on("error", (err) => {
                if (!responseSent) {
                    responseSent = true;
                    res.writeHead(502, { ...ISOLATION_HEADERS, "Content-Type": "application/json" });
                    res.end(JSON.stringify({ jsonrpc: "2.0", id: null, error: { code: -32001, message: `Control socket error: ${err.message}` } }));
                }
            });
        });
        return;
    }

    // 404
    res.writeHead(404, { ...ISOLATION_HEADERS, "Content-Type": "text/plain" });
    res.end("Not found: " + pathname);
});

await initDistro();

server.listen(PORT, HOST, () => {
    console.log(`\nchitin-web-console listening on http://${HOST}:${PORT}/console`);
    console.log(`Alpine distro: ${alpineDistroPath || "(unavailable)"}`);
});
