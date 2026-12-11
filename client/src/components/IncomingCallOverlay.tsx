import { Phone, PhoneOff } from 'lucide-react';
import { useAppStore } from '../store/useAppStore';
import { Avatar } from './Avatar';

export function IncomingCallOverlay() {
  const {
    user,
    incomingCall,
    activeCall,
    acceptIncomingCall,
    declineIncomingCall,
    hangupActiveCall
  } = useAppStore();

  if (incomingCall) {
    return (
      <div className="fixed bottom-5 right-5 z-50 w-80 rounded-2xl border border-[var(--nx-green)]/40 bg-[var(--nx-bg-rail)] p-4 shadow-2xl">
        <div className="flex items-center gap-3">
          <Avatar user={incomingCall.caller} size="lg" showPresence={false} speaking />
          <div className="min-w-0 flex-1">
            <div className="text-xs font-bold uppercase tracking-wider text-[var(--nx-green)]">
              Incoming Call
            </div>
            <div className="truncate text-base font-bold text-white">
              {incomingCall.caller.displayName}
            </div>
            <div className="text-xs text-[var(--nx-text-faint)]">Direct Voice &amp; Stream Call</div>
          </div>
        </div>

        <div className="mt-4 flex gap-2">
          <button
            type="button"
            onClick={declineIncomingCall}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-xl bg-[var(--nx-red)] py-2 text-xs font-semibold text-white hover:bg-[var(--nx-red-hover)] cursor-pointer"
          >
            <PhoneOff className="h-4 w-4" />
            Decline
          </button>
          <button
            type="button"
            onClick={() => void acceptIncomingCall()}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-xl bg-[var(--nx-green)] py-2 text-xs font-semibold text-white hover:bg-[var(--nx-green-hover)] cursor-pointer"
          >
            <Phone className="h-4 w-4" />
            Accept
          </button>
        </div>
      </div>
    );
  }

  if (activeCall && activeCall.status === 'ringing' && activeCall.caller.id === user?.id) {
    return (
      <div className="fixed bottom-5 right-5 z-50 flex w-72 items-center justify-between rounded-2xl border border-white/10 bg-[var(--nx-bg-rail)] px-4 py-3 shadow-2xl">
        <div>
          <div className="text-xs font-bold text-[var(--nx-accent)]">Calling Friend...</div>
          <div className="text-xs text-[var(--nx-text-faint)]">Waiting for answer</div>
        </div>
        <button
          type="button"
          onClick={hangupActiveCall}
          className="rounded-full bg-[var(--nx-red)] p-2 text-white hover:bg-[var(--nx-red-hover)] cursor-pointer"
          title="Cancel Call"
        >
          <PhoneOff className="h-4 w-4" />
        </button>
      </div>
    );
  }

  return null;
}
