# Full replacement

The default package provides the J15 Rust service, supervisor and offline German/English browser UI. The optional upstream frontend is built separately. Device behavior follows the installed February release and sanitized live captures. Simulated room geometry, trajectories and battery curves are invented. Retain the original boot recovery path and Home Assistant identities.

The browser must exercise room, zone and favorite jobs through the same firmware and MQTT paths as the physical system. Acceptance covers all 23 design boards, capability discovery, accessible controls and stale-state handling. The existing release limits apply with an additional 180 KiB gzip initial JS/CSS limit, 2 MiB installed UI limit and 2.5 s throttled-tablet interaction target. Verify the 0.05-core idle target on the physical device during owner acceptance.
