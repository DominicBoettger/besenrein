# C10 single-zone acquisition

The owner used the existing REST service on Valetudo 2026.02.0 (`e4c924f`) with firmware V6.65.529 and returned the trace level to info. The request contained one rectangle with a per-zone iterations value of 1. The log contains a 25-byte setting and a 15-byte acknowledgement 76 ms later. The REST start window first records robot cleaning at 165.0 s. The separate home window first records returning at 6.2 s and docked at 17.3 s.

This reviewed snapshot contains 250 start frames and 122 return frames. The rectangle and dock data use fabricated values. See the capture review for the retained and transformed fields. [Review](../REVIEW.md)
