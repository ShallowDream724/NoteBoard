import { useCallback, useEffect, useRef } from 'react';
import { invoke, isTauri } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { useLayoutStore } from '../../stores/layoutStore';
import { showToast } from '../../stores/toastStore';

const PRESENTATION_ENDED = 'nb://native-specialty-board-presentation-ended';

export function useBoardPresentation() {
  const presenting = useLayoutStore(state => state.boardPresentationMode);
  const setPresenting = useLayoutStore(state => state.setBoardPresentationMode);
  const embedded = isTauri() && getCurrentWindow().label === 'nb-native-specialty';
  const desired = useRef(presenting);
  const operation = useRef(Promise.resolve());
  const sequence = useRef(0);
  const previousFullscreen = useRef<boolean | null>(null);

  const apply = useCallback(async (enabled: boolean, request: number) => {
    if (embedded) {
      await invoke('native_specialty_board_presentation', { request: enabled ? request : null });
      return;
    }
    const window = getCurrentWindow();
    if (enabled && previousFullscreen.current === null) {
      const before = await window.isFullscreen();
      if (!before) await window.setFullscreen(true);
      previousFullscreen.current = before;
    } else if (!enabled && previousFullscreen.current !== null) {
      const before = previousFullscreen.current;
      if (await window.isFullscreen() !== before) await window.setFullscreen(before);
      previousFullscreen.current = null;
    }
  }, [embedded]);

  const requestMode = useCallback((enabled: boolean) => {
    const request = ++sequence.current;
    desired.current = enabled;
    setPresenting(enabled);
    operation.current = operation.current.then(async () => {
      if (sequence.current !== request) return;
      try {
        await apply(enabled, request);
      } catch (error) {
        console.error('切换画板演示失败:', error);
        if (sequence.current === request) {
          desired.current = !enabled;
          setPresenting(!enabled);
          showToast(enabled ? '无法进入全屏演示，请稍后重试' : '无法退出全屏演示，请按 Esc 重试', 'error');
        }
      }
    });
  }, [apply, setPresenting]);

  const toggle = useCallback(() => requestMode(!desired.current), [requestMode]);

  useEffect(() => {
    if (!embedded) return;
    let mounted = true;
    let unlisten: (() => void) | undefined;
    void getCurrentWindow().listen<number>(PRESENTATION_ENDED, ({ payload }) => {
      if (mounted && payload === sequence.current) {
        sequence.current++;
        desired.current = false;
        setPresenting(false);
      }
    }).then(remove => {
      if (mounted) unlisten = remove;
      else remove();
    }).catch(error => console.error('无法监听画板演示状态:', error));
    return () => { mounted = false; unlisten?.(); };
  }, [embedded, setPresenting]);

  useEffect(() => {
    const handleKey = (event: KeyboardEvent) => {
      if (!desired.current) return;
      if (event.key === 'Escape') {
        event.preventDefault();
        event.stopPropagation();
        requestMode(false);
      } else if (embedded && event.ctrlKey && !event.shiftKey && !event.altKey &&
                 (event.key === 'PageUp' || event.key === 'PageDown')) {
        event.preventDefault();
        event.stopPropagation();
        void invoke('native_specialty_board_switch_tab', { reverse: event.key === 'PageUp' })
          .catch(error => console.error('无法切换标签:', error));
      }
    };
    window.addEventListener('keydown', handleKey, true);
    return () => window.removeEventListener('keydown', handleKey, true);
  }, [embedded, requestMode]);

  useEffect(() => () => {
    if (!desired.current) return;
    const request = ++sequence.current;
    desired.current = false;
    setPresenting(false);
    operation.current = operation.current
      .then(() => apply(false, request))
      .catch(error => console.error('卸载画板时退出演示失败:', error));
  }, [apply, setPresenting]);

  return { presenting, toggle };
}
