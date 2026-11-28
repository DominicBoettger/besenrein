# Implementation order

1. Build workspace, walking demo and continuous gates.
2. Restart the child with bounded backoff and log bounded memory samples.
3. Verify signed monotonic updates, docked/idle and DND eligibility, persist rollback state.
4. Test one-command install, migration, uninstall and interrupted swaps.

Use the evidence and limits in the constitution and parity matrix. Record the exact test command and any hardware dependency with the result.
