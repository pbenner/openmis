# OpenMIS

OpenMIS is a planned Rust implementation compatible with openBIS 7.0.0, with a web UI,
Linux desktop client, and Python/Rust APIs. The application is under construction.
The current workspace contains the specification, task list, reference-download tools,
and initial build infrastructure. No working service or compatibility certification
is claimed yet.

- [Development setup and checks](docs/development.md)
- [Specification and terminology](specs/001-openmis-foundation/spec.md)
- [Implementation tasks](specs/001-openmis-foundation/tasks.md)
- [Reference source and release downloads](references/openbis/README.md)
- [Reference deployment prerequisites](dev/README.md)

Use the local uv environment for Python tooling. Run `source dev/environment.sh` before
direct Cargo commands when using the workspace-local Rust toolchain, or use `make`.
