# Bastion

A security-first, agent-focused task manager built in Rust.

Bastion is a CLI-first tool with a minimal web frontend, designed for orchestrating AI agents at scale. Inspired by [galaxy-map](https://github.com/terminus-labs-ai/galaxy-map), rebuilt from scratch in Rust with a proper security model, RAG context retrieval, and blazing-fast performance.

## Key Features

- **Rust-based**: Single-binary deployment. Sub-millisecond task operations.
- **Security-first**: API key auth per agent, role-based access control, scoped permissions, immutable audit trail.
- **CLI-first**: Powerful CLI as the primary interface. REST API for programmatic access. Web dashboard for monitoring.
- **Agent-focused**: Designed for how AI agents work — atomic task claiming, dependency resolution, specialization matching.
- **Task Engine**: Configurable state machine, hierarchical project plans, priority queuing, blocked-by dependencies.
- **RAG Context**: Optional semantic search over stored context (local embeddings via ONNX, no external services required).

## Architecture

Bastion is a Cargo workspace with four crates:

- **bastion-core** — Domain models, task engine, SQLite store, auth, config
- **bastion-server** — Axum REST API + web frontend
- **bastion-cli** — clap-based CLI
- **bastion-web** — HTMX + askama dashboard (embedded in the server binary)

See [ARCHITECTURE.md](ARCHITECTURE.md) for the full design and [BACKLOG.md](BACKLOG.md) for the development roadmap.

## Status

Under active development. Not yet ready for use.

## License

MIT
