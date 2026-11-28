# C13 manifest (natural error, partial)
- Valetudo 2026.02.0 (e4c924f), firmware V6.65.529. Source: live, read-only (`GET /api/v2/events`) plus the C11 mop_wash trace and timeline.
- Natural error found: starting the mop wash at the dock (C11 `mop_wash`) made REST `status` switch from `docked` (dock `cleaning`) to `error` after about 29 s; Valetudo raised `ErrorStateValetudoEvent` "Mop Dock Clean Water Tank empty or not installed" (processed=false). Status returned to `docked`/dock `idle` after the owner refilled the tank and emptied the dirty tank. This confirms the C11 cause.
- Available for correlation: C11/mop_wash.jsonl (frames incl. status polls before and after the error) and mop_wash.timeline.json (6 s polls).
- Missing: no map change, no firmware timeout and no reconnect happened naturally; the pre-error poll attributes (error code field) were not polled. No fault injection was done.
