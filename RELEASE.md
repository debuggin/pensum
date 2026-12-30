**Breaking change** — `change` now accepts a whole text only when the field is empty. To edit existing
text or a comment, send one passage per call in `old` and its replacement in `new`. Include enough
surrounding text for `old` to match exactly once.

The hook that shows task news when you send a message now accepts `--news WORD ...` to show only
comments that begin with one of those words. It still reports work that agents give back.
