const MINIMUM = [11, 5, 1] as const;
const VERSION_PATTERN = /^(\d+)\.(\d+)\.(\d+)(-[0-9A-Za-z.-]+)?(\+[0-9A-Za-z.-]+)?$/;

/**
 * Tell whether an npm version can publish with trusted publishing (OIDC).
 * npm added this in 11.5.1. A pre-release of 11.5.1 sorts below it, as in semver.
 */
export function supportsTrustedPublishing(version: string): boolean {
  const match = VERSION_PATTERN.exec(version.trim());
  if (!match) {
    return false;
  }
  const parts = [Number(match[1]), Number(match[2]), Number(match[3])];
  const isPreRelease = match[4] !== undefined;
  for (let i = 0; i < MINIMUM.length; i++) {
    if (parts[i] !== MINIMUM[i]) {
      return parts[i] > MINIMUM[i];
    }
  }
  return !isPreRelease;
}
