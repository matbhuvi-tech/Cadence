import React from 'react';
import { Home, Library, Search } from 'lucide-react';

export type TabId = 'home' | 'library' | 'search';

interface TabBarProps {
  activeTab: TabId;
  onSelectTab: (tab: TabId) => void;
  variant?: 'bottom' | 'rail';
}

const TABS: { id: TabId; label: string; icon: React.ComponentType<{ className?: string }> }[] = [
  { id: 'home', label: 'Home', icon: Home },
  { id: 'library', label: 'Library', icon: Library },
  { id: 'search', label: 'Search', icon: Search },
];

export const TabBar: React.FC<TabBarProps> = ({
  activeTab,
  onSelectTab,
  variant = 'bottom',
}) => {
  if (variant === 'rail') {
    return (
      <nav
        aria-label="Primary navigation"
        className="hidden lg:flex lg:w-20 lg:flex-col lg:shrink-0 border-r border-zinc-800/60 bg-[#0D0E11] px-2 py-3 gap-1.5"
      >
        {TABS.map(({ id, label, icon: Icon }) => {
          const isActive = activeTab === id;
          return (
            <button
              key={id}
              type="button"
              onClick={() => onSelectTab(id)}
              aria-current={isActive ? 'page' : undefined}
              className={`flex flex-col items-center justify-center gap-1 px-1 min-h-[64px] rounded-xl text-[11px] font-medium focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2 ${
                isActive
                  ? 'bg-[#D4AF37]/15 text-[#D4AF37] border border-[#D4AF37]/30'
                  : 'text-zinc-400 hover:text-zinc-100 hover:bg-zinc-900/70 border border-transparent'
              }`}
            >
              <Icon className="w-5 h-5 shrink-0" />
              <span>{label}</span>
            </button>
          );
        })}
      </nav>
    );
  }

  return (
    <nav
      aria-label="Primary navigation"
      className="lg:hidden shrink-0 bg-[#0D0E11]/95 backdrop-blur-md border-t border-zinc-800/60 px-4 pt-2 pb-[calc(var(--sab)+0.5rem)] z-30"
    >
      <div className="flex items-center justify-around max-w-md mx-auto">
        {TABS.map(({ id, label, icon: Icon }) => {
          const isActive = activeTab === id;
          return (
            <button
              key={id}
              type="button"
              onClick={() => onSelectTab(id)}
              aria-current={isActive ? 'page' : undefined}
              className={`flex flex-col items-center justify-center py-1.5 px-5 min-w-[72px] min-h-[48px] rounded-xl transition-all focus-visible:outline-2 focus-visible:outline-[#D4AF37] focus-visible:outline-offset-2 ${
                isActive
                  ? 'text-[#D4AF37]'
                  : 'text-zinc-500 hover:text-zinc-300'
              }`}
            >
              <Icon
                className={`w-5 h-5 transition-transform ${
                  isActive ? 'scale-110' : ''
                }`}
              />
              <span className="text-[11px] font-medium mt-1">{label}</span>
            </button>
          );
        })}
      </div>
    </nav>
  );
};
