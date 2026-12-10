import { useEffect } from 'react';
import { useAppStore } from './store/useAppStore';
import { audioEngine } from './webrtc/audioEngine';
import { ServerConnectScreen } from './components/ServerConnectScreen';
import { ServerRail } from './components/ServerRail';
import { ChannelSidebar } from './components/ChannelSidebar';
import { ChatArea } from './components/ChatArea';
import { VoiceStage } from './components/VoiceStage';
import { FriendsPanel } from './components/FriendsPanel';
import { MemberList } from './components/MemberList';
import { GoLiveModal } from './components/GoLiveModal';
import { SettingsModal } from './components/SettingsModal';
import { ServerModals } from './components/ServerModals';
import { IncomingCallOverlay } from './components/IncomingCallOverlay';
import { UserProfileModal } from './components/UserProfileModal';
import { UserContextMenu } from './components/UserContextMenu';
import { NotificationToasts } from './components/NotificationToasts';

export function App() {
  const {
    user,
    initializing,
    connected,
    viewMode,
    activeTextChannelId,
    showVoiceStage,
    showMemberList,
    voiceChannelId,
    activeModal,
    audioPrefs,
    toast,
    bootstrapSession,
    toggleMute
  } = useAppStore();

  const isElectron = Boolean(window.unicornDesktop?.isElectron);

  useEffect(() => {
    void bootstrapSession();
  }, [bootstrapSession]);

  // Push-to-Talk in-window key handling
  useEffect(() => {
    if (!audioPrefs.pttEnabled) {
      audioEngine.setPttPressed(false);
      return;
    }

    function onKeyDown(e: KeyboardEvent) {
      const target = e.target as HTMLElement | null;
      if (target && (target.tagName === 'INPUT' || target.tagName === 'TEXTAREA')) return;
      if (e.code === audioPrefs.pttKey) {
        audioEngine.setPttPressed(true);
      }
    }

    function onKeyUp(e: KeyboardEvent) {
      if (e.code === audioPrefs.pttKey) {
        audioEngine.setPttPressed(false);
      }
    }

    window.addEventListener('keydown', onKeyDown);
    window.addEventListener('keyup', onKeyUp);
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      window.removeEventListener('keyup', onKeyUp);
    };
  }, [audioPrefs.pttEnabled, audioPrefs.pttKey]);

  // Electron global shortcut listeners
  useEffect(() => {
    if (!window.unicornDesktop) return;
    let pttTimer: number | null = null;
    const unsubPtt = window.unicornDesktop.onPttTrigger(() => {
      audioEngine.setPttPressed(true);
      if (pttTimer !== null) window.clearTimeout(pttTimer);
      pttTimer = window.setTimeout(() => audioEngine.setPttPressed(false), 350);
    });
    const unsubMute = window.unicornDesktop.onMuteToggle(() => {
      toggleMute();
    });
    return () => {
      unsubPtt();
      unsubMute();
      if (pttTimer !== null) window.clearTimeout(pttTimer);
    };
  }, [toggleMute]);

  if (initializing) {
    return (
      <div className="flex h-full w-full items-center justify-center bg-[#1e1f22] text-sm text-[#949ba4]">
        Connecting to Unicorn...
      </div>
    );
  }

  if (!user) {
    return <ServerConnectScreen />;
  }

  return (
    <div className="flex h-full w-full flex-col bg-[#1e1f22] text-[#dbdee1]">
      {isElectron && (
        <div className="app-drag-region flex h-8 shrink-0 items-center justify-between border-b border-black/30 bg-[#1e1f22] px-4 text-xs font-medium text-[#949ba4]">
          <div className="flex items-center gap-2">
            <span className="font-bold text-white">Unicorn</span>
            <span
              className={`h-2 w-2 rounded-full ${connected ? 'bg-[#23a55a]' : 'bg-[#f0b232]'}`}
              title={connected ? 'Connected' : 'Reconnecting...'}
            />
          </div>
          <span className="pr-32 text-[11px] text-[#80848e]">
            Free Local GPU Streaming • Source 60 FPS
          </span>
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-hidden">
        <ServerRail />
        <ChannelSidebar />

        <main className="flex min-w-0 flex-1 overflow-hidden">
          {showVoiceStage && voiceChannelId ? (
            <VoiceStage />
          ) : viewMode === 'home' && !activeTextChannelId ? (
            <FriendsPanel />
          ) : (
            <ChatArea />
          )}

          {viewMode === 'server' && showMemberList && !showVoiceStage && <MemberList />}
        </main>
      </div>

      {activeModal === 'goLive' && <GoLiveModal />}
      {activeModal === 'settings' && <SettingsModal />}
      <ServerModals />
      <UserProfileModal />
      <UserContextMenu />
      <NotificationToasts />
      <IncomingCallOverlay />

      {toast && (
        <div
          className={`fixed bottom-5 left-1/2 z-50 -translate-x-1/2 rounded-xl px-4 py-2 text-xs font-semibold text-white shadow-xl ${
            toast.kind === 'error' ? 'bg-[#f23f43]' : 'bg-[#232428] border border-white/10'
          }`}
        >
          {toast.message}
        </div>
      )}
    </div>
  );
}
export default App;
