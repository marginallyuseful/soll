/// Tests for the JSONC comment-stripping utility.
///
/// Covers:
/// - CFW-001: strip_jsonc_comments function
///   - Line comments stripped
///   - Block comments stripped
///   - Trailing commas before `}` stripped
///   - Trailing commas before `]` stripped
///   - Comments inside JSON strings NOT stripped
///   - Block comment markers inside strings NOT stripped
///   - Empty input returns empty output
///   - Already-valid JSON passes through unchanged
///   - Nested block comment markers (no crash)
///   - Mixed comments and trailing commas in realistic wrangler.jsonc
mod jsonc {
    use soll_core::jsonc::strip_jsonc_comments;

    // ============================================================
    // Line comments
    // ============================================================

    #[test]
    fn strips_line_comment_at_end_of_line() {
        let input = r#"{ "key": "value" // this is a comment
}"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    #[test]
    fn strips_line_comment_on_its_own_line() {
        let input = r#"{
// this whole line is a comment
"key": "value"
}"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    // ============================================================
    // Block comments
    // ============================================================

    #[test]
    fn strips_single_line_block_comment() {
        let input = r#"{ "key": /* inline comment */ "value" }"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    #[test]
    fn strips_multi_line_block_comment() {
        let input = r#"{
/*
 * This is a multi-line
 * block comment
 */
"key": "value"
}"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    // ============================================================
    // Trailing commas
    // ============================================================

    #[test]
    fn strips_trailing_comma_before_closing_brace() {
        let input = r#"{ "key": "value", }"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    #[test]
    fn strips_trailing_comma_before_closing_bracket() {
        let input = r#"["a", "b", "c", ]"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        let arr = parsed.as_array().unwrap();
        assert_eq!(arr.len(), 3);
        assert_eq!(arr[2], "c");
    }

    #[test]
    fn strips_trailing_comma_with_whitespace_before_closing() {
        let input = r#"{
  "key": "value",
}"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    #[test]
    fn strips_trailing_comma_with_comment_between_comma_and_closing() {
        let input = r#"{
  "key": "value",
  // trailing comment
}"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    // ============================================================
    // Strings containing comment-like sequences must survive
    // ============================================================

    #[test]
    fn preserves_double_slash_inside_string() {
        let input = r#"{ "url": "http://example.com" }"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["url"], "http://example.com");
    }

    #[test]
    fn preserves_block_comment_markers_inside_string() {
        let input = r#"{ "pattern": "/* not a comment */" }"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["pattern"], "/* not a comment */");
    }

    #[test]
    fn preserves_escaped_quote_inside_string() {
        let input = r#"{ "msg": "say \"hello\" // world" }"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["msg"], r#"say "hello" // world"#);
    }

    // ============================================================
    // Edge cases
    // ============================================================

    #[test]
    fn empty_input_returns_empty_output() {
        let result = strip_jsonc_comments("");
        assert_eq!(result, "");
    }

    #[test]
    fn valid_json_passes_through_unchanged() {
        let input = r#"{"key": "value", "num": 42, "arr": [1, 2, 3]}"#;
        let result = strip_jsonc_comments(input);
        // Must still parse identically.
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
        assert_eq!(parsed["num"], 42);
        assert_eq!(parsed["arr"][2], 3);
    }

    #[test]
    fn nested_block_comment_markers_do_not_crash() {
        // Inner `/*` is just text inside the first block comment — the comment
        // ends at the first `*/`.
        let input = r#"{ "key": /* outer /* inner */ "value" }"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["key"], "value");
    }

    // ============================================================
    // Realistic wrangler.jsonc
    // ============================================================

    #[test]
    fn realistic_wrangler_jsonc() {
        let input = r#"{
  // Worker name
  "name": "my-worker",

  /* Compatibility settings */
  "compatibility_date": "2024-01-01",

  "main": "src/index.ts",

  "vars": {
    "API_URL": "https://api.example.com/v1", // production API
    "DEBUG": "false",
  },

  "routes": [
    {
      "pattern": "example.com/*",
      "zone_name": "example.com",
    },
  ],

  /*
   * KV namespace bindings
   */
  "kv_namespaces": [
    {
      "binding": "MY_KV",
      "id": "abc123",
    },
  ],
}"#;
        let result = strip_jsonc_comments(input);
        let parsed: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(parsed["name"], "my-worker");
        assert_eq!(parsed["compatibility_date"], "2024-01-01");
        assert_eq!(parsed["main"], "src/index.ts");
        assert_eq!(parsed["vars"]["API_URL"], "https://api.example.com/v1");
        assert_eq!(parsed["vars"]["DEBUG"], "false");
        assert_eq!(parsed["routes"][0]["pattern"], "example.com/*");
        assert_eq!(parsed["kv_namespaces"][0]["binding"], "MY_KV");
    }
}
