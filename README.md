# OpenMIS

OpenMIS is a planned Rust implementation compatible with openBIS 7.0.0, with a web UI,
Linux desktop client, and Python/Rust APIs. The application is under construction.
The workspace includes Rust services, a shared web UI, development Linux packages,
and native openBIS compatibility fixtures. Implementation and release qualification
are ongoing; full compatibility is not yet certified. See the
[implementation status](specs/001-openmis-foundation/implementation-status.md) for
completed work, measured checks and remaining tasks.

- [Development setup and checks](docs/development.md)
- [SDK workflows and executable examples](examples/README.md)
- [Local SDK packaging and qualification](docs/sdk-packages.md)
- [Installed SDK native conformance](docs/sdk-conformance.md)
- [Linux desktop installation and use](docs/desktop.md)
- [Graphical test setup and evidence](docs/graphical-tests.md)
- [Specification and terminology](specs/001-openmis-foundation/spec.md)
- [Implementation tasks](specs/001-openmis-foundation/tasks.md)
- [Reference source and release downloads](references/openbis/README.md)
- [Reference deployment prerequisites](dev/README.md)

Use the local uv environment for Python tooling. Run `source dev/environment.sh` before
direct Cargo commands when using the workspace-local Rust toolchain, or use `make`.
