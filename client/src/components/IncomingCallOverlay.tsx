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
      <div className="fixed bottom-5 right-5 z-50 w-80 rounded-2xl border border-[#23a55a]/40 bg-[#1e1f22] p-4 shadow-2xl">
        <div className="flex items-center gap-3">
          <Avatar user={incomingCall.caller} size="lg" showPresence={false} speaking />
          <div className="min-w-0 flex-1">
            <div className="text-xs font-bold uppercase tracking-wider text-[#23a55a]">
              Incoming Call
            </div>
            <div className="truncate text-base font-bold text-white">
              {incomingCall.caller.displayName}
            </div>
            <div className="text-xs text-[#949ba4]">Direct Voice &amp; Stream Call</div>
          </div>
        </div>

        <div className="mt-4 flex gap-2">
          <button
            type="button"
            onClick={declineIncomingCall}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-xl bg-[#f23f43] py-2 text-xs font-semibold text-white hover:bg-[#d83538] cursor-pointer"
          >
            <PhoneOff className="h-4 w-4" />
            Decline
          </button>
          <button
            type="button"
            onClick={() => void acceptIncomingCall()}
            className="flex flex-1 items-center justify-center gap-1.5 rounded-xl bg-[#23a55a] py-2 text-xs font-semibold text-white hover:bg-[#1e8e4c] cursor-pointer"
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
      <div className="fixed bottom-5 right-5 z-50 flex w-72 items-center justify-between rounded-2xl border border-white/10 bg-[#1e1f22] px-4 py-3 shadow-2xl">
        <div>
          <div className="text-xs font-bold text-[#5865f2]">Calling Friend...</div>
          <div className="text-xs text-[#949ba4]">Waiting for answer</div>
        </div>
        <button
          type="button"
          onClick={hangupActiveCall}
          className="rounded-full bg-[#f23f43] p-2 text-white hover:bg-[#d83538] cursor-pointer"
          title="Cancel Call"
        >
          <PhoneOff className="h-4 w-4" />
        </button>
      </div>
    );
  }

  return null;
}
