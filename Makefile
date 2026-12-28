SHELL := /bin/bash
.SHELLFLAGS := -eu -o pipefail -c
export BASH_ENV := $(CURDIR)/dev/environment.sh

ifneq ($(wildcard $(CURDIR)/.cache/cargo/bin/rustup),)
export RUSTUP_HOME := $(CURDIR)/.cache/rustup
export CARGO_HOME := $(CURDIR)/.cache/cargo
export PATH := $(CARGO_HOME)/bin:$(PATH)
endif
export UV_CACHE_DIR := $(CURDIR)/.cache/uv

.PHONY: help setup format format-check lint lint-core typecheck test-unit test-integration check check-core build-ui architecture contract-check

help:
	@echo 'setup          Install locked Python development dependencies'
	@echo 'format         Format Rust and Python sources'
	@echo 'check          Required full formatting, lint, type and unit checks (needs desktop libraries)'
	@echo 'check-core     Server/tooling checks without the desktop native dependencies'
	@echo 'test-integration  Run external-service tests; missing fixtures fail explicitly'
	@echo 'build-ui       Compile the shared UI for WASM'

setup:
	uv sync --frozen --all-packages --group dev

format:
	cargo fmt --all
	uv run --frozen ruff format python tools tests

format-check:
	cargo fmt --all -- --check
	uv run --frozen ruff format --check python tools tests

lint:
	cargo clippy --locked --workspace --all-targets --all-features -- -D warnings
	uv run --frozen ruff check python tools tests

lint-core:
	cargo clippy --locked --workspace --exclude openmis-desktop --all-targets --all-features -- -D warnings
	uv run --frozen ruff check python tools tests

typecheck:
	uv run --frozen mypy

test-unit:
	cargo test --locked --workspace --exclude openmis-desktop --lib --bins
	cargo test --locked -p xtask --test commands
	cargo test --locked -p xtask --test architecture
	cargo test --locked -p openmis-contracts --test wire_values
	cargo test --locked -p openmis-compatibility --test mutation-permissions
	cargo test --locked -p openmis-compatibility --test property-rows
	cargo test --locked -p openmis-compatibility --test relation-rules
	cargo test --locked -p openmis-compatibility --test lifecycle-rules
	cargo test --locked -p openmis-compatibility --test lifecycle-graph
	cargo test --locked -p openmis-compatibility --test storage-layout
	cargo test --locked -p openmis-compatibility --test assessment
	cargo test --locked -p openmis-server --test configuration
	cargo test --locked -p openmis-server --test auth
	cargo test --locked -p openmis-server --test ui-assets
	cargo test --locked -p openmis-ui --test foundation
	uv run --frozen pytest -q -m 'not integration'

test-integration:
	cargo test --locked -p xtask --test native-compatibility -- --test-threads=1
	cargo test --locked -p xtask --test recovery -- --test-threads=1
	cargo test --locked -p openmis-server --test integration
	cargo test --locked -p openmis-server --test providers
	cargo test --locked -p openmis-server --test auth-http
	cargo test --locked -p openmis-server --test native-dispatch
	cargo test --locked -p openmis-compatibility --test access
	cargo test --locked -p openmis-compatibility --test organization
	cargo test --locked -p openmis-compatibility --test research
	cargo test --locked -p openmis-compatibility --test datasets
	cargo test --locked -p openmis-compatibility --test definitions
	cargo test --locked -p openmis-compatibility --test behaviors
	cargo test --locked -p openmis-compatibility --test records
	cargo test --locked -p openmis-compatibility --test relations
	cargo test --locked -p openmis-compatibility --test history
	cargo test --locked -p openmis-compatibility --test storage-catalog
	cargo test --locked -p openmis-compatibility --test assessment-catalog
	cargo test --locked -p openmis-compatibility --test identifiers
	cargo test --locked -p openmis-coordination --test control
	cargo test --locked -p openmis-coordination --test sessions
	cargo test --locked -p openmis-coordination --test operations -- --test-threads=1
	cargo test --locked -p openmis-coordination --test participants
	cargo test --locked -p openmis-coordination --test fencing
	cargo build --locked -p openmis-coordination --example fencing_probe
	cargo test --locked -p openmis-coordination --test storage_fencing
	cargo test --locked -p openmis-coordination --test fencing_controller
	cargo test --locked -p openmis-coordination --test storage_participant
	cargo test --locked -p openmis-coordination --test coordinator
	cargo test --locked -p openmis-coordination --test fenced_recovery
	cargo test --locked -p openmis-coordination --test publication
	cargo test --locked -p openmis-coordination --test native_files
	cargo test --locked -p openmis-coordination --test canonical_reads
	cargo test --locked -p openmis-coordination --test native_organization
	cargo test --locked -p openmis-compatibility --test property-storage
	cargo test --locked -p openmis-compatibility --test lifecycle-values
	cargo test --locked -p openmis-compatibility --test lifecycle-storage
	cargo test --locked -p openmis-coordination --test jobs
	cargo test --locked -p openmis-coordination --test cursors
	cargo test --locked -p openmis-coordination --test handover
	cargo test --locked -p openmis-coordination --test handover_physical
	cargo test --locked -p openmis-coordination --test job_recovery
	cargo test --locked -p openmis-coordination --test cancellation
	cargo test --locked -p openmis-coordination --test operation_queries
	cargo test --locked -p openmis-server --test worker
	uv run --frozen pytest -q -m integration

build-ui:
	cargo build --locked -p openmis-ui --target wasm32-unknown-unknown

architecture:
	cargo run --locked -p xtask -- architecture check --root "$(CURDIR)"

contract-check:
	cargo run --locked -p xtask -- contract validate --scope schemas --root "$(CURDIR)"

check: format-check architecture contract-check lint typecheck test-unit
	cargo test --locked -p openmis-desktop

check-core: format-check architecture contract-check lint-core typecheck test-unit

