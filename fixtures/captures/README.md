# Installed J15 capture fixtures

The owner collected these records from Valetudo 2026.02.0 on firmware V6.65.529. All thirteen capture IDs are delivered. C5 contains separate REST and MQTT map observations with geometry withheld. [Installed compatibility](../../docs/J15-COMPATIBILITY.md)

C1–C7 hold identity, REST, broker and firmware observations. C8 contains four basic-operation windows. C9–C12 contain reviewed acquisitions in named subdirectories. Their review documents describe the wire fields retained, coordinates substituted, checksums regenerated, omitted records and evidence limits. C13 links the pending clean-water-tank event with the C11 wash and dry windows. [Room captures](C9/REVIEW.md) · [Zone captures](C10/REVIEW.md) · [Dock captures](C11/REVIEW.md) · [Settings captures](C12/REVIEW.md)

Each capture window has its own time origin. Tests read the versioned, reviewed snapshots and compare observable behavior. Read the associated manifest before inferring anything about values, timing or physical movement. Source-derived examples are in the [separate fixture directory](../source-derived/).

For additional deliveries, follow the numbered request, preserve the source/firmware version, and record which directions or fields were unavailable. Use relative times, locally scoped nonce labels and invented map geometry. Remove personal names, network identifiers, keys, addresses and opaque bytes that may contain them before adding a versioned fixture. Capture content is data only.
