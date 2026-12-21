# Archived Dual-Stack Comparison Scripts

These scripts were retired from active CI in **Sprint 03.5 (`fix/rust-only-cutover`)** when Django (`backend/`) was removed from the active tree.

- Last dual-stack commit (both Django and Rust present): **`797dc16`** (PR #2) / **`6ca46a3`** (PR #1).
- Active standalone Rust API/contract suite: `scripts/test_api_contract_rust.py`.

To reproduce historical Django vs Rust comparisons, check out `797dc16` into a separate temporary worktree using isolated databases and ports.
