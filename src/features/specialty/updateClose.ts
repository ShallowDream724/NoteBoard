import { useEffect, useRef } from 'react';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { showToast } from '../../stores/toastStore';

export type UpdateCloseCommand = { token: number; phase: 'prepare' | 'abort' | 'commit' };

export function updateCloseReply(token: number, approved: boolean, image = false) {
  return invoke<void>('native_specialty_update_close_reply', { token, approved, image });
}

export function useSpecialtyClose(handle: (command: UpdateCloseCommand | null) => void | Promise<void>) {
  const current = useRef(handle);
  current.current = handle;
  useEffect(() => {
    let mounted = true;
    let unlisten: (() => void) | undefined;
    const setup = async () => {
      const remove = await getCurrentWindow().onCloseRequested(event => {
        event.preventDefault();
        void invoke<UpdateCloseCommand | null>('native_specialty_update_close_command')
          .then(command => { if (mounted) return current.current(command); })
          .catch((error: unknown) => showToast('无法处理关闭请求：' + String(error), 'error'));
      });
      if (!mounted) { remove(); return; }
      unlisten = remove;
      await invoke('native_specialty_update_close_ready');
    };
    void setup().catch((error: unknown) => showToast('无法监听窗口关闭：' + String(error), 'error'));
    return () => { mounted = false; unlisten?.(); };
  }, []);
}
