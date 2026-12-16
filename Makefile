.PHONY: release web test

release: web
	cargo build --locked --release -p auto-server

web:
	npm --prefix web ci
	npm --prefix web run build

test: web
	npm --prefix web test
	cargo test --workspace --locked --features auto-server/crash-tests
