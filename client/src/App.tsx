import { useEffect } from 'react';
import { useAppStore } from './store/useAppStore';
import { audioEngine } from './webrtc/audioEngine';
import { ServerConnectScreen } from './components/ServerConnectScreen';
import { ServerRail } from './components/ServerRail';
import { ChannelSidebar } from './components/ChannelSidebar';
import { DmProfileSidebar } from './components/ProfileCard';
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
import { QuickSwitchModal } from './components/QuickSwitchModal';
import { SearchModal } from './components/SearchModal';
import { ShortcutsModal } from './components/ShortcutsModal';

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
    toggleMute,
    mentionCounts
  } = useAppStore();

  const isElectron = Boolean(window.unicornDesktop?.isElectron);

  useEffect(() => {
    void bootstrapSession();
  }, [bootstrapSession]);

  useEffect(() => {
    const total = Object.values(mentionCounts).reduce((a, b) => a + b, 0);
    document.title =
      total > 0
        ? `(${total}) Unicorn — Native 60 FPS Voice, Chat & Stream`
        : 'Unicorn — Native 60 FPS Voice, Chat & Stream';
  }, [mentionCounts]);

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

  const dmProfile = useAppStore((state) => state.viewMode === 'home' && state.showDmProfile
    ? state.dmThreads.find((thread) => thread.channelId === state.activeTextChannelId)?.peer
    : undefined);

  if (initializing) {
    return (
      <div className="flex h-full w-full items-center justify-center bg-[var(--nx-bg-rail)] text-sm text-[var(--nx-text-faint)]">
        Connecting to Unicorn...
      </div>
    );
  }

  if (!user) {
    return <ServerConnectScreen />;
  }

  return (
    <div className="nx-workspace flex h-full w-full flex-col text-[var(--nx-text-body)]">
      {isElectron && (
        <div className="app-drag-region flex h-8 shrink-0 items-center justify-between border-b border-black/30 bg-[var(--nx-bg-rail)] px-4 text-xs font-medium text-[var(--nx-text-faint)]">
          <div className="flex items-center gap-2">
            <span className="font-bold text-white">Unicorn</span>
            <span
              className={`h-2 w-2 rounded-full ${connected ? 'bg-[var(--nx-green)]' : 'bg-[var(--nx-amber)]'}`}
              title={connected ? 'Connected' : 'Reconnecting...'}
            />
          </div>
          <span className="pr-32 text-[11px] text-[var(--nx-text-placeholder)]">
            Free Local GPU Streaming • Source 60 FPS
          </span>
        </div>
      )}

      <div className="flex min-h-0 flex-1 overflow-hidden">
        <ServerRail />
        <ChannelSidebar />

        <main className="relative flex min-w-0 flex-1 overflow-hidden">
          {showVoiceStage && voiceChannelId ? (
            <VoiceStage />
          ) : viewMode === 'home' && !activeTextChannelId ? (
            <FriendsPanel />
          ) : (
            <ChatArea />
          )}

          {dmProfile && !showVoiceStage && <DmProfileSidebar profile={dmProfile} />}
          {viewMode === 'server' && showMemberList && !showVoiceStage && <MemberList />}
        </main>
      </div>

      {activeModal === 'goLive' && <GoLiveModal />}
      {activeModal === 'settings' && <SettingsModal />}
      <ServerModals />
      <UserProfileModal />
      <UserContextMenu />
      <NotificationToasts />
      <QuickSwitchModal />
      {activeModal === 'search' && <SearchModal />}
      {activeModal === 'shortcuts' && <ShortcutsModal />}
      <IncomingCallOverlay />

      {toast && (
        <div
          className={`fixed bottom-5 left-1/2 z-50 -translate-x-1/2 rounded-xl px-4 py-2 text-xs font-semibold text-white shadow-xl ${
            toast.kind === 'error' ? 'bg-[var(--nx-red)]' : 'bg-[var(--nx-bg-elevated)] border border-white/10'
          }`}
        >
          {toast.message}
        </div>
      )}
    </div>
  );
}
export default App;
