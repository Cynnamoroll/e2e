import type { Session } from './connection.ts';

/**
 * Reads a node's checked state from Chromium's accessibility tree, which also
 * knows a role and state set through `ElementInternals`. Returns `null` when
 * the tree gives the node no checked state, and `false` for `mixed`.
 */
export async function checkedInAxTree(session: Session, node: { readonly backendNodeId: number } | { readonly objectId: string }): Promise<boolean | null> {
  const { nodes } = await session.send('Accessibility.getPartialAXTree', { ...node, fetchRelatives: false });
  const checked: unknown = nodes[0]?.properties?.find((property) => property.name === 'checked')?.value.value;
  return checked === undefined ? null : checked === true || checked === 'true';
}
