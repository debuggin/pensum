**Breaking change** — `change` now accepts a whole text only when the field is empty. To edit existing
text or a comment, send one passage per call in `old` and its replacement in `new`. Include enough
surrounding text for `old` to match exactly once.

The hook that shows task news when you send a message now accepts `--news WORD ...` to show only
comments that begin with one of those words. With this filter, the hook tells you once when an
agent gives work back and shows matching replies separately.

When `add` finds a similar unfinished item, it asks you to compare the two and decide whether they
cover the same work. Once someone claims an item, `next` stops showing it as given back.
