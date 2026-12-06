# Security

## Reporting a vulnerability

Please do not open a public issue for a security problem. Use GitHub's private vulnerability reporting (the repository's **Security** tab, then **Report a vulnerability**). Include what you found, how to reproduce it, and the Coqui commit.

You can expect an acknowledgement within a week. This is a small project maintained by one person, so fixes are made as time allows; please allow a reasonable period before disclosing.

## What matters most

- Escapes from the script sandbox (a note's Scheme reaching files, processes, the network or JavaScript).
- Anything that lets a note's output inject HTML or script past the allowlisted writer.
- A restricted audience (the MCP server, LLM chat) reading or learning of a note whose `coqui:permissions` do not allow it. See [docs/CONCERNS.md](docs/CONCERNS.md) for what is already known.
- Weaknesses in how vaults are encrypted or how the passphrase is handled. Vaults are SQLCipher files; Coqui adds no cryptography of its own.
- The MCP server: it listens on 127.0.0.1 behind a bearer token ([docs/How to share notes with an AI.md](<docs/How to share notes with an AI.md>)).

## Supported versions

Coqui has not had a stable release. Only the latest commit on `main` is supported.
