import type { LocatorExpression } from '@e2e-dev/core/engine';

/** Returns `expression` without its `nth`, `first`, and `last` parts, so it matches every element its positions chose from. */
export function withoutIndexes(expression: LocatorExpression): LocatorExpression {
  switch (expression.kind) {
    case 'index':
      return withoutIndexes(expression.source);
    case 'query': {
      const scope = expression.scope === undefined ? undefined : withoutIndexes(expression.scope);
      return scope === undefined || scope === expression.scope ? expression : { ...expression, scope };
    }
    case 'filter': {
      const source = withoutIndexes(expression.source);
      return source === expression.source ? expression : { ...expression, source };
    }
    case 'custom': {
      const source = expression.source === undefined ? undefined : withoutIndexes(expression.source);
      const scope = expression.scope === undefined ? undefined : withoutIndexes(expression.scope);
      return source === expression.source && scope === expression.scope ? expression : { ...expression, ...(source === undefined ? {} : { source }), ...(scope === undefined ? {} : { scope }) };
    }
    case 'union': {
      const left = withoutIndexes(expression.left);
      const right = withoutIndexes(expression.right);
      return left === expression.left && right === expression.right ? expression : { ...expression, left, right };
    }
  }
}
