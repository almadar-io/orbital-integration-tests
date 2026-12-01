<!-- Gap ledger for this repo: the source of truth for its open gaps. -->
# orbital-integration-tests — open gaps

Every open gap this repo owns lives here. This file is the source of truth; the monorepo's `docs/Almadar_Gaps.md` only rolls it up.

- **One entry per gap:** `- **<code>** — <what is wrong and where>. <owning package> [mechanical|architectural] — <evidence, prevention rung>`.
- **Codes:** new gaps use this repo's prefix `G-ORBITAL-INTEGRATION-TESTS-`. Take the "Next code" below, then bump it in the same edit. Codes are never reused or renamed.
- **Close by deleting.** Remove the entry in the same commit as the fix.

Next code: `G-ORBITAL-INTEGRATION-TESTS-002`
- **G-ORBITAL-INTEGRATION-TESTS-001** [mechanical] — `lolo_parity_harness::http1_listen_parity::std_http_server_opens_the_event_stream_on_a_ticket` fails on the erlang branch after main was merged into it (P-058, 2026-12-01), cause not found. The test fires `MINT_TICKET { clientId, requestId: 0 }` on `StreamTicketer` from the harness's own thread; `TICKET_TOKEN_MINT`, `TOKEN_DRAWN`, `TOKEN_SAVED` and `TOKEN_MINTED` are emitted and `TICKET_MINTED` never is, so the wait times out. The sibling `std_http_server_answers_two_concurrent_mints`, which mints through `POST /api/events/ticket` as a browser does, passes, and `std-stream-ticket.lolo` is the same text as before the merge, so the served path works; what is open is why the direct entry's `TOKEN_MINTED` does not reach the ticket trait (a delivery to another owner the harness does not drive, or the harness reading only its own dispatch's outcomes). Whether it failed before the merge is not known: the full target was not in the branch's checkpoint list. orbital-integration-tests (harness) or orbital-core. Reproduce: `cargo test -p orbital-integration-tests --test it http1_listen_parity`. Prevention rung: (3) the verifiers; the whole target joins the checkpoint list. Severity: medium. Root cause: one-off.
