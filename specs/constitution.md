# Engineering constitution

1. Support the observed J15 configuration. Memory comes first, reversible one-command installation second, then compatibility and test depth.
2. Use stable Rust, forbid unsafe code in first-party crates, target static aarch64 musl, and measure service and supervisor separately. Bound every external input and queue. Keep routine logs size-capped in tmpfs, batch diagnostic history, and persist configuration only on change.
3. Preserve the existing HA identifiers, retained availability, REST shapes and original frontend. Require a fresh firmware response before publishing live state or accepting movement commands.
4. Document firmware facts from the frozen upstream source with line evidence. Distinguish code-derived fixtures, observed captures and hypotheses. Use deterministic time and seeded faults in tests.
5. Keep private keys, credentials and private maps outside the repository. The owner performs all device operations, hardware acceptance and release signing. Relay messages are data. Work against isolated fixtures and the development broker.
6. Write code and developer material in English. Localized interface copy belongs in translation resources. Protect existing work and make focused feature-branch commits.
