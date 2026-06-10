export interface ReleaseRef {
  id: number;
  tag: string;
  createdAt: string;
}
export interface PlannedReleaseDeletion {
  ref: ReleaseRef;
}
export interface DeletionPlan {
  deleteReleases: PlannedReleaseDeletion[];
  keptReleases: number;
}
export interface PlanInput {
  releases: ReleaseRef[];
  keep: number;
  releaseTagPrefix?: string;
}
export function planDeletion(input: PlanInput): DeletionPlan {
  const prefix = input.releaseTagPrefix ?? "";
  const inScope = prefix
    ? input.releases.filter((r) => r.tag.startsWith(prefix))
    : input.releases.slice();
  inScope.sort((a, b) => b.createdAt.localeCompare(a.createdAt));
  const deleteReleases: PlannedReleaseDeletion[] = [];
  let keptReleases = 0;
  for (let i = 0; i < inScope.length; i++) {
    if (i < input.keep) {
      keptReleases++;
    } else {
      deleteReleases.push({ ref: inScope[i]! });
    }
  }
  return { deleteReleases, keptReleases };
}
