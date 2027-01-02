# OpenMIS

OpenMIS is a planned Rust implementation compatible with openBIS 7.0.0, with a web UI,
Linux desktop client, and Python/Rust APIs. The application is under construction.
The workspace includes Rust services, a shared web UI, development Linux packages,
and native openBIS compatibility fixtures. Implementation and release qualification
are ongoing; full compatibility is not yet certified. See the
[implementation status](specs/001-openmis-foundation/implementation-status.md) for
completed work, measured checks and remaining tasks.

## Start without openBIS

Use [the standalone configuration](dev/openmis.standalone.toml) with PostgreSQL
18 and [separate setup and runtime roles](docs/server-configuration.md#standalone-first-launch).
With the five example URL variables set, run the installed binary from any directory.

```sh
openmis-server config check --config /absolute/path/site.toml
openmis-server serve --config /absolute/path/site.toml
```

The first server creates an empty research database and a control database.
Save the generated installation ID and remove the three privileged setup
credentials. The example exposes health on loopback. [Enroll an administrator](docs/operations.md#standalone-enrollment-and-saves)
to access records. Space creation also needs a verified worker. Existing
configurations without a mode continue to select openBIS.

## Project resources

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
