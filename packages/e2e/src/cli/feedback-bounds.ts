/**
 * Option choices and text limits for `e2e feedback`. Apart from
 * `feedback.ts` so the CLI defines the flags without loading it.
 */

export const FEEDBACK_TYPES = ['bug', 'docs', 'feature', 'other'] as const;
export type FeedbackType = (typeof FEEDBACK_TYPES)[number];

/** The most characters each text field may hold. */
export const FEEDBACK_LIMITS = {
  message: 2000,
  task: 1500,
  expected: 1500,
  actual: 1500,
  approach: 1500,
  repro: 1500,
  command: 200,
  agent: 200,
} as const;

export type FeedbackField = keyof typeof FEEDBACK_LIMITS;

/** The most characters an error code may hold. */
export const ERROR_CODE_LIMIT = 64;
