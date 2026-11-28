# C10 two-zone acquisition

This separate owner-approved REST run used the same installed Valetudo and firmware as the single-zone run. Both requested rectangles carried nested `iterations: 2`. The 35-byte setting contains two slots with a pass byte of 1 in each. The 15-byte acknowledgement arrived 99 ms later. The REST start window first records robot cleaning at 169.1 s. The separate home window first records returning at 9.6 s and docked at 53.4 s.

This reviewed snapshot contains 295 start frames and 242 return frames. Shapes, spacing and dock geometry are fabricated. A type-4 error notification in the return window had zero type, description and station index. Its uninterpreted trailing bytes are cleared. [Review](../REVIEW.md)
