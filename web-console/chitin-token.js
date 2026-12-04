#!/usr/bin/env node
// chitin-token — Generate JWT tokens for chitin web console
// Usage: node chitin-token.js --user <username> [--expiry 1h] [--secret <jwt-secret>]

import jwt from "jsonwebtoken";

const args = process.argv.slice(2);
const userIdx = args.indexOf("--user");
const expiryIdx = args.indexOf("--expiry");
const secretIdx = args.indexOf("--secret");

if (userIdx === -1 || !args[userIdx + 1]) {
    console.error("Usage: node chitin-token.js --user <username> [--expiry 1h] [--secret <jwt-secret>]");
    process.exit(1);
}

const username = args[userIdx + 1];
const expiry = expiryIdx !== -1 && args[expiryIdx + 1] ? args[expiryIdx + 1] : "1h";
const secret = secretIdx !== -1 && args[secretIdx + 1] 
    ? args[secretIdx + 1] 
    : process.env.CHITIN_JWT_SECRET || "chitin-dev-secret-change-in-production";

const token = jwt.sign({ sub: username }, secret, { expiresIn: expiry });
console.log(token);
