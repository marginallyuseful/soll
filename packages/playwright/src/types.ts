/** Configuration for the soll Playwright fixture. */
export interface SollPlaywrightConfig {
  /** Glob patterns for tests that always run regardless of mapping. */
  alwaysRun?: string[];
  /** File patterns that trigger ALL tests when changed. */
  runAllTriggers?: string[];
  /** Base branch for git diff (auto-detected if omitted). */
  baseBranch?: string;
  /** Additional in-scope origins for recording. */
  inScopeOrigins?: string[];
  /** URL patterns for HMR/dev-server infrastructure to ignore. */
  hmrPatterns?: RegExp[];
}
