.PHONY: check build integration package

check:
	cargo fmt --all -- --check
	cargo clippy --workspace --all-targets --locked -- -D warnings
	cargo test --workspace --locked
	cargo check --workspace --locked

build:
	cargo build --workspace --locked

integration: build
	docker build -t tunnelx-test-sshd tests/openssh
	python3 tests/openssh/run.py

TARGET_DIR := $(or $(CARGO_TARGET_DIR),target)
PACKAGE := tunnelx-linux-x86_64
DIST := $(TARGET_DIR)/dist

package:
	test "$$(uname -sm)" = "Linux x86_64"
	cargo build --workspace --release --locked
	mkdir -p "$(DIST)"
	tar --transform='s|^|$(PACKAGE)/|' --mode='go-w' -czf "$(DIST)/$(PACKAGE).tar.gz" README.md \
	    -C "$(abspath $(TARGET_DIR))/release" tunnelx tunnelxd \
	    -C "$(CURDIR)/packaging/linux" install.sh uninstall.sh empty.toml example.toml tunnelx.service
	cd "$(DIST)" && sha256sum $(PACKAGE).tar.gz > $(PACKAGE).tar.gz.sha256

.PHONY: systemd-test
systemd-test: package
	tests/systemd/run.sh
