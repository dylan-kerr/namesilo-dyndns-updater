#!/bin/bash
watchexec -w src "cargo clippy --all-targets --all-features \
    && cargo llvm-cov --all-features \
    && cargo llvm-cov report --lcov --output-path lcov.info \
    && cargo run"
