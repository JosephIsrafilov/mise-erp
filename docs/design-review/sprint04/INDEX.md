# Sprint 04 · POS & Owner Dashboard Screenshot Index

All screenshots are real Playwright captures against the isolated Rust-only stack (`mise-s04-be` + `mise-s04-fe` + PostgreSQL 16 `mise_s04_e2e`) running the single mandatory `+48.00 AZN` control shift dataset (`POS-HYB`, `REG-POS-1`, `AZN`, `Asia/Baku`). Zero secrets, zero mocked responses.

| # | File | Viewport | Role / State |
|---:|---|---:|---|
| 01 | [01_pos_open_shift_1440.png](01_pos_open_shift_1440.png) | 1440×900 | Cashier — open shift gate (`50,00 ₼` float), simulated payment badge, zero UUID inputs |
| 02 | [02_pos_register_1440.png](02_pos_register_1440.png) | 1440×900 | Cashier — active shift side-by-side catalog & cart (`SHF-...`, expected cash `50,00 ₼`) |
| 03 | [03_pos_receipt_cash_1440.png](03_pos_receipt_cash_1440.png) | 1440×900 | Cashier — Sale 1 completed via barcode Enter scan (`POS-TSH-M`, cash `25,00 ₼`, tendered `50,00 ₼`, change `25,00 ₼`) |
| 04 | [04_pos_split_payment_1440.png](04_pos_split_payment_1440.png) | 1440×900 | Cashier — Sale 3 split simulated payment (`POS-MNT-01`, cash `10,00 ₼` paid, `30,00 ₼` remaining on card) |
| 05 | [05_pos_register_1024.png](05_pos_register_1024.png) | 1024×768 | Cashier — tablet side-by-side layout, zero horizontal overflow |
| 06 | [06_pos_register_az_1024.png](06_pos_register_az_1024.png) | 1024×768 | Cashier — Azerbaijani (`AZ`) localization check on POS register |
| 07 | [07_pos_register_390.png](07_pos_register_390.png) | 390×844 | Cashier — mobile layout with pinned bottom cart bar (`Корзина (1) · 25,00 ₼`), zero horizontal overflow |
| 08 | [08_pos_refund_pending_cashier.png](08_pos_refund_pending_cashier.png) | 1440×900 | Cashier — refund requested for `POS-TSH-M` (`−25,00 ₼`), status `pending_approval` (cannot self-approve) |
| 09 | [09_pos_refund_approved_owner.png](09_pos_refund_approved_owner.png) | 1440×900 | Owner — second browser context approves refund (`Эльчин Гасанов → Анар Алиев`), status `completed` |
| 10 | [10_pos_close_shift_1440.png](10_pos_close_shift_1440.png) | 1440×900 | Cashier — shift close dialog (`expected 60,00 ₼`, `counted 60,00 ₼`, `discrepancy 0,00 ₼`) |
| 11 | [11_owner_dashboard_pos_1440.png](11_owner_dashboard_pos_1440.png) | 1440×900 | Owner — live auto-refreshed dashboard (`48,00 ₼` net sales, `3` sales, `25,00 ₼` refunds, `45,00 ₼` gross profit ≠ net profit, `0` open shifts, `804,00 ₼` stock value, audit trail & FIFO ledger) |
| 12 | [12_pos_shifts_owner_1440.png](12_pos_shifts_owner_1440.png) | 1440×900 | Owner — shift history showing closed control shift with `48,00 ₼` net sales, `60,00 ₼` expected/counted cash, `0,00 ₼` discrepancy |
