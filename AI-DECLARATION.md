---
version: "0.1.1"
level: auto
---

# AI declaration

This file follows the [AI-DECLARATION.md specification](https://github.com/DimwitLabs/AI-DECLARATION.md#specification).

## Notes

- We use AI coding agents, especially [Claude Code](https://claude.com/product/claude-code) and [Codex](https://openai.com/codex/), for design drafts, implementation, testing, documentation and review. Agents can complete individual tasks end to end. The maintainer sets project direction and approves scope and releases.
- The declaration covers how we develop OxideVault. The desktop app runs locally without an AI service.
- The project uses [automated checks](docs/agents/testing.md) and a [cryptography review checklist](docs/security/crypto-checklist.md). OxideVault has yet to undergo an independent security audit. See the [threat model](docs/security/threat-model.md) for the project's current security assumptions.
