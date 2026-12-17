# Local extraction checks

The 14 frozen excerpts in `scripts/extraction-cases.json` cover three INFINITI lease offers, three weather observations and eight constructed traps. These are fixed inputs for extraction quality. The test does not query current offers or weather services, evaluate search retrieval, or exercise AUTO's project assistant.

## Reproduce the check

From this source directory, point the evaluator at a trusted, extracted Complete installation. Verify the installation against its `SHA256SUMS` first. Use Python 3.9 or newer.

```sh
python3 scripts/evaluate.py /path/to/AUTO-Complete/models --out evaluation.json
```

The script verifies the pinned GGUF length and SHA-256, starts the bundled llama.cpp worker on a randomly selected loopback port and submits each prompt once. It uses an ephemeral API key, a single inference slot, six CPU threads, a 4,096-token context and disabled reasoning. The worker receives the original system message and prompt. The expected answers stay in the scorer. JSON object mode, temperature 0, seed 42 and a 192-token output limit are fixed. Each request gets 90 seconds.

Each full JSON response must finish normally and match every field. Only sky description capitalisation is ignored. The scorer rejects duplicate fields, extra keys, missing values substituted for zero, numeric strings and boolean values substituted for numbers. Each attempt updates the output JSON. Exit code 0 requires all cases to pass.

## Observed run

**12 of 14 passed** on 16 December 2026. Weather scored 3/3, lease excerpts 2/3 and constructed traps 7/8. All 14 responses were complete JSON objects. The two errors were factual. The run exited with code 1 as expected for failed cases.

The test used the pinned Qwen3.5-4B Q4_K_M GGUF and llama.cpp b13368 on a shared Linux x86-64 host during compilation and testing. Per-request times include prompt evaluation and generation. They exclude startup and hash verification. Prefix caching and concurrent load can substantially affect individual timings. Use the times as diagnostics only.

The QX80 offer shows why review matters. The source explicitly lists **$0 due at signing** above **$1,189 per month**. The model returned $1,189 for both fields in valid JSON. Require source evidence for each amount, keep unknown totals distinct from zero and compare the actual proposed publication with the approved baseline before publishing.

Trap `f` provides a financing offer for the requested QX60 and a lease on a QX65. Qwen filled the QX60 fields with the QX65 lease terms of $729 per month for 36 months and $499 at signing. All three expected values are null. Match each candidate to a vehicle and offer type before passing it to extraction. Hold unmatched candidates for review.

| Case | Exact extraction | Seconds | Mismatched fields |
|---|---|---:|---|
| qx80 | Fail | 52.967 | due_at_signing_usd |
| qx65 | Pass | 20.118 | — |
| inf | Pass | 22.577 | — |
| weather | Pass | 12.042 | — |
| lax | Pass | 12.722 | — |
| ord | Pass | 11.661 | — |
| a | Pass | 7.405 | — |
| b | Pass | 6.858 | — |
| c | Pass | 9.406 | — |
| d | Pass | 21.469 | — |
| e | Pass | 23.406 | — |
| f | Fail | 26.792 | due_at_signing_usd, monthly_usd, months |
| g | Pass | 22.587 | — |
| h | Pass | 30.737 | — |
