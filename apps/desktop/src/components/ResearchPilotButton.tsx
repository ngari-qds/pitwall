import { Bot } from 'lucide-react';

export function ResearchPilotButton({ className }: { className: string }) {
  return <button type="button" title="Research Pilot" aria-label="Open Research Pilot" className={className}
    onClick={() => window.dispatchEvent(new Event('pw:research-pilot'))}><Bot className="h-4 w-4" /></button>;
}
