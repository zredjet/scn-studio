// 永続 AI 実行履歴（`.cache/ai-history.json`）の取得・全ウィンドウ同期フック（T6-08、D104）。

import { useCallback, useEffect, useRef, useState } from "react";
import { aiHistoryList, onAiHistoryChanged } from "../core/api.ts";
import type { AiHistoryList } from "../core/types.ts";

export interface UseAiHistoryOptions {
  readonly projectRoot: string | null;
  readonly sessionId: number | null;
  readonly openSeq: number;
}

export function useAiHistory(opts: UseAiHistoryOptions) {
  const { projectRoot, sessionId, openSeq } = opts;
  const sessionIdRef = useRef(sessionId);
  sessionIdRef.current = sessionId;

  const [list, setList] = useState<AiHistoryList | null>(null);
  const [loading, setLoading] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const seqRef = useRef(0);

  const reload = useCallback(() => {
    const seq = ++seqRef.current;
    if (projectRoot === null || sessionIdRef.current === null) {
      setList(null);
      setError(null);
      setLoading(false);
      return;
    }
    setLoading(true);
    aiHistoryList(sessionIdRef.current)
      .then((res) => {
        if (seq !== seqRef.current) return;
        setList(res);
        setError(null);
      })
      .catch((err: unknown) => {
        if (seq !== seqRef.current) return;
        setError(String(err));
      })
      .finally(() => {
        if (seq === seqRef.current) setLoading(false);
      });
  }, [projectRoot]);

  useEffect(() => {
    void projectRoot;
    void openSeq;
    setList(null);
    setError(null);
  }, [projectRoot, openSeq]);

  useEffect(() => {
    void projectRoot;
    void sessionId;
    void openSeq;
    reload();
  }, [projectRoot, sessionId, openSeq, reload]);

  useEffect(() => {
    let live = true;
    const unlisten = onAiHistoryChanged((payload) => {
      if (!live) return;
      if (
        sessionIdRef.current !== null &&
        payload.session_id !== sessionIdRef.current
      ) {
        return;
      }
      reload();
    });
    return () => {
      live = false;
      void unlisten.then((f) => f());
    };
  }, [reload]);

  return {
    list,
    loading,
    error,
    reload,
  };
}
