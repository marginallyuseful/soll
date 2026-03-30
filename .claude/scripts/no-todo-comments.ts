/**
 * PreToolUse hook that blocks Write/Edit/MultiEdit when the content
 * contains TODO, FIXME, HACK, or XXX marker comments.
 *
 * Reads the tool input JSON from stdin.
 * Exits 2 to block the tool call, 0 to allow it.
 */

const input = await new Response(Deno.stdin.readable).text();
const json = JSON.parse(input);

// Extract the text to check depending on the tool
const tool = json.tool_name as string | undefined;
let texts: string[] = [];

if (tool === "Write") {
  if (json.tool_input?.content) texts.push(json.tool_input.content);
} else if (tool === "Edit") {
  if (json.tool_input?.new_string) texts.push(json.tool_input.new_string);
} else if (tool === "MultiEdit") {
  const edits = json.tool_input?.edits;
  if (Array.isArray(edits)) {
    for (const edit of edits) {
      if (edit.new_string) texts.push(edit.new_string);
    }
  }
}

// Match // TODO, // FIXME, // HACK, // XXX and # variants (with optional parenthesized tag)
const pattern = /(?:\/\/|#)\s*(?:TODO|FIXME|HACK|XXX)\b/;

for (const text of texts) {
  if (pattern.test(text)) {
    console.error(
      "BLOCKED: content contains a TODO/FIXME/HACK/XXX comment. " +
      "Remove or resolve it before writing."
    );
    Deno.exit(2);
  }
}

Deno.exit(0);
