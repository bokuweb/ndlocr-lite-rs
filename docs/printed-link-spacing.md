# Printed link spacing

For a short uppercase Latin label followed by a colon and an HTTP(S) link,
restore one missing space only when the crop shows separate capital letters,
a narrow two-dot colon, and a larger blank interval before a tall initial h.
Measure colored ink as well as black so the first blue letter bounds the gap.
Keep the link byte-for-byte intact. Reject tight joins, ambiguous marks,
internal URL punctuation, already spaced text and missing visual evidence.
Use the existing horizontal print confidence gate.
