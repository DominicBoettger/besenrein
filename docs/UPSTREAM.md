# Reference revisions

| Use | Repository | Tag | Commit |
| --- | --- | --- | --- |
| Installed J15 behavior and firmware protocol | https://github.com/Hypfer/Valetudo | 2026.02.0 | e4c924f1cf68da2753133677cbef42efb6ff0c3f |
| Original research checkout, source-derived fixtures and bundled frontend | https://github.com/Hypfer/Valetudo | 2026.10.0 | 78267517d3036258322b6760ba8a9979d197e249 |
| Map consumer contract | https://github.com/sca075/mqtt_vacuum_camera | 2026.10.0 | 26531196de60728c4d00cf211ceccc6469cff7fa |

C1 records the installed full Valetudo commit, the Eureka J15 Max Ultra implementation and firmware V6.65.529. Device-facing compatibility follows that installation. The October checkout remains pinned for reproducing research line references, the synthetic fixtures and the optional legacy frontend. See the [capture and tag comparison](J15-COMPATIBILITY.md).

Recreate the research checkout with `git clone --depth 1 --branch 2026.10.0 https://github.com/Hypfer/Valetudo reference/valetudo`. Use a separate checkout for the installed tag to keep the research tree read-only. These commands reproduce the upstream comparison.

```sh
git clone --branch 2026.02.0 https://github.com/Hypfer/Valetudo /tmp/j15-valetudo-tags
git -C /tmp/j15-valetudo-tags rev-parse '2026.02.0^{commit}' '2026.10.0^{commit}'
git -C /tmp/j15-valetudo-tags diff 2026.02.0 2026.10.0 -- backend/lib/msmart backend/lib/robots/midea backend/lib/mqtt backend/lib/entities/map backend/lib/webserver
```

Verify both commit IDs against the table. Install upstream build dependencies only in a separate build directory.
