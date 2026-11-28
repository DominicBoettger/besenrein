# C6 startup timeline (partial, sanitized from /api/v2/valetudo/log/content, current boot, relative to MSmartDummycloud listeners)
- t0: MSmartDummycloud MQTT listening on 127.0.13.37:8883 and HTTPS on :443 (same second).
- t0+0.03s: Bonjour services started. t0+0.11s: connected to home MQTT broker.
- t0+5.5s: first state poll fails with MSmartTimeoutError (no firmware client connected yet). t0+10.7s: MQTT handle refresh also times out.
- t0+25.5s: first firmware MQTT client connects; t0+36.2s: second firmware MQTT client connects (client ids are serial-based and redacted).
- NTP time sync to valetudo.pool.ntp.org fails with timeout at about t0+10s (robot has no internet or blocked NTP).
- The system clock jumps (2017 -> 2026) inside the same log: clock is not trustworthy at boot.
Missing: the manual-restart incident logs and disconnect entries (log buffer holds only this boot, 3.8 kB).
