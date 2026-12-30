// Wave 2（実行履歴の再採用・複数モデル並列比較・一括バッチ点検）で共有する採用アダプタ型（T6-08〜T6-10、D104）。

import type {
  AiFinding,
  CachedSummary,
  FileChange,
  FindingRecord,
  IdeaCandidate,
  PriorLineProvenance,
  SceneSummary,
  SkeletonScene,
} from "../core/types.ts";
import type { FindingFixAi } from "./FindingFixDrawer.tsx";

export interface DraftAdoptOutcome {
  readonly ok: boolean;
  readonly message: string;
  readonly changes?: readonly FileChange[];
  readonly priorLineProvenance?: readonly PriorLineProvenance[];
}

export interface SummaryAdoptOutcome {
  readonly ok: boolean;
  readonly message: string;
  readonly scene: string;
  readonly changes?: readonly FileChange[];
  readonly priorSummaryCache?: CachedSummary | null;
  readonly writtenSummaryCache?: CachedSummary | null;
}

export interface SummaryUndoOutcome {
  readonly error: string | null;
  readonly storyRestored: boolean;
}

export interface SkeletonAdoptOutcome {
  readonly ok: boolean;
  readonly message: string;
  readonly changes?: readonly FileChange[];
  readonly priorLineProvenance?: readonly PriorLineProvenance[];
}

export interface IdeasAdoptOutcome {
  readonly ok: boolean;
  readonly message: string;
}

/** 履歴・比較・バッチから安全に採用・復元・エディタ連携するための統一アダプタ。 */
export interface AiAdoptAdapter {
  readonly sessionId: number | null;
  readonly scenes: readonly SceneSummary[];
  readonly chapters: readonly string[];
  readonly savedVersion: number;
  readonly textVersion: number;
  readonly notesVersion?: number;
  readonly findingFix: FindingFixAi;
  /** 実制作ファイル（`i18n/<lang>.yaml`・`notes/comments.yaml`）への採用・Undo 完了通知（T6-11・T6-12）。 */
  readonly onProductionMutated?: (info: {
    readonly file: string;
    readonly lang?: string | null;
  }) => void;
  readonly onWriteDraft: (params: {
    readonly file: string;
    readonly scene: string;
    readonly body: readonly string[];
    readonly task: string;
    readonly model: string;
  }) => Promise<DraftAdoptOutcome>;
  readonly onAdoptSummary: (params: {
    readonly file: string;
    readonly scene: string;
    readonly summary: string;
  }) => Promise<SummaryAdoptOutcome>;
  readonly onUndoSummary: (params: {
    readonly scene: string;
    readonly changes: readonly FileChange[];
    readonly priorSummaryCache: CachedSummary | null;
    readonly writtenSummaryCache?: CachedSummary | null;
    readonly skipStoryRestore?: boolean;
  }) => Promise<SummaryUndoOutcome>;
  readonly onWriteSkeleton: (params: {
    readonly file: string | null;
    readonly newChapter: string | null;
    readonly scenes: readonly SkeletonScene[];
    readonly route: string | null;
    readonly task: string;
    readonly model: string;
  }) => Promise<SkeletonAdoptOutcome>;
  readonly onAddIdeas: (params: {
    readonly candidates: readonly IdeaCandidate[];
    readonly task: string;
    readonly model: string;
  }) => Promise<IdeasAdoptOutcome>;
  readonly onGoToFinding: (finding: AiFinding) => void;
  readonly onOpenScene: (sceneId: string) => void;
  readonly onImportFindings: (
    records: readonly FindingRecord[],
    replaceKeys?: readonly {
      readonly task: string;
      readonly target: string | null;
    }[],
  ) => void;
}
