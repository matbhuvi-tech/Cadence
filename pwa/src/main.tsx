import React from 'react';
import ReactDOM from 'react-dom/client';
import App from './App';
import { MusicRequest } from './MusicRequest';
import './styles/globals.css';

ReactDOM.createRoot(document.getElementById('root')!).render(
  <React.StrictMode>
    {import.meta.env.MODE === 'voice-test' ?
      <main className="m-auto max-w-sm p-6 text-center">
        <h1 className="text-2xl font-semibold">Cadence voice test</h1>
        <p className="my-4 text-zinc-300">Record your seven music searches and check how well Whisper large-v3 understood them. Your earlier test sets are still available.</p>
        <MusicRequest initialHost={import.meta.env.VITE_VOICE_HOST} />
      </main> : <App />}
  </React.StrictMode>
);

