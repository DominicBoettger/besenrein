# Device observations

The installed software reported firmware V6.65.529 and Valetudo 2026.02.0. Sanitized captures show a local firmware client using two MQTT/TLS connections and one HTTPS connection. It restarted after two cleaning runs. The request preceding either restart is unknown.

Over approximately three hours, the client logged 1,323 map-part uploads, 259 map list uploads, 25 health checks, 20 file upload negotiations and nine event uploads. Every logged response was HTTP 200. The device redirected eleven vendor time-service names to a local address and had no NTP listener. The installed software listened for mDNS and SSDP. The local replacement implements mDNS and uses MQTT discovery for Home Assistant.

In a 95-minute docked observation the installed upstream process used 5,591 CPU seconds over 5,707 elapsed seconds and 82.6–84.5 MB RSS. The earlier mixed-use observation was 0.58 core over 557 minutes. The Rust measurements use synthetic workloads on a development host. Physical acceptance remains outstanding. See [measurement methodology](MEMORY-TESTS.md).
