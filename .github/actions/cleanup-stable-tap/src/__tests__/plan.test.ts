import { describe, it, expect } from "bun:test";
import { planDeletion, type ReleaseRef } from "../lib/plan";

const rel = (id: number, tag: string, createdAt: string): ReleaseRef => ({
  id,
  tag,
  createdAt,
});

describe("planDeletion", () => {
  it("deletes oldest releases beyond keep limit", () => {
    const releases = [
      rel(1, "soll-0.0.1-aaa", "2026-01-01T00:00:00Z"),
      rel(2, "soll-0.0.1-bbb", "2026-01-02T00:00:00Z"),
      rel(3, "soll-0.0.1-ccc", "2026-01-03T00:00:00Z"),
      rel(4, "soll-0.0.1-ddd", "2026-01-04T00:00:00Z"),
    ];
    const plan = planDeletion({ releases, keep: 2 });
    expect(plan.keptReleases).toBe(2);
    expect(plan.deleteReleases).toHaveLength(2);
    const deletedIds = plan.deleteReleases.map((d) => d.ref.id).sort();
    expect(deletedIds).toEqual([1, 2]);
  });

  it("keeps the N most recent by createdAt regardless of id order", () => {
    const releases = [
      rel(10, "soll-0.0.1-aaa", "2026-01-03T00:00:00Z"),
      rel(11, "soll-0.0.1-bbb", "2026-01-01T00:00:00Z"),
      rel(12, "soll-0.0.1-ccc", "2026-01-04T00:00:00Z"),
      rel(13, "soll-0.0.1-ddd", "2026-01-02T00:00:00Z"),
    ];
    const plan = planDeletion({ releases, keep: 2 });
    const deletedIds = plan.deleteReleases.map((d) => d.ref.id);
    expect(deletedIds).not.toContain(10);
    expect(deletedIds).not.toContain(12);
    expect(deletedIds).toContain(11);
    expect(deletedIds).toContain(13);
  });

  it("filters by releaseTagPrefix, ignoring out-of-scope releases", () => {
    const releases = [
      rel(1, "soll-0.0.1-aaa", "2026-01-01T00:00:00Z"),
      rel(2, "soll-0.0.1-bbb", "2026-01-02T00:00:00Z"),
      rel(3, "other-release", "2026-01-03T00:00:00Z"),
    ];
    const plan = planDeletion({ releases, keep: 1, releaseTagPrefix: "soll-" });
    expect(plan.deleteReleases).toHaveLength(1);
    expect(plan.deleteReleases[0]!.ref.id).toBe(1);
    expect(plan.keptReleases).toBe(1);
  });

  it("handles empty release list gracefully", () => {
    const plan = planDeletion({ releases: [], keep: 2 });
    expect(plan.deleteReleases).toHaveLength(0);
    expect(plan.keptReleases).toBe(0);
  });

  it("handles keep=0 by deleting all in-scope releases", () => {
    const releases = [
      rel(1, "soll-0.0.1-aaa", "2026-01-01T00:00:00Z"),
      rel(2, "soll-0.0.1-bbb", "2026-01-02T00:00:00Z"),
    ];
    const plan = planDeletion({ releases, keep: 0 });
    expect(plan.deleteReleases).toHaveLength(2);
    expect(plan.keptReleases).toBe(0);
  });

  it("keeps all releases when count <= keep", () => {
    const releases = [
      rel(1, "soll-0.0.1-aaa", "2026-01-01T00:00:00Z"),
      rel(2, "soll-0.0.1-bbb", "2026-01-02T00:00:00Z"),
    ];
    const plan = planDeletion({ releases, keep: 2 });
    expect(plan.deleteReleases).toHaveLength(0);
    expect(plan.keptReleases).toBe(2);
  });
});
