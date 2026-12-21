import { useState } from "react";
import { Bot, LoaderCircle, Send, X } from "lucide-react";
import { Button } from "@/components/Button";
import { ModelPicker } from "@/components/ModelPicker";
import { askBookmarks } from "@/lib/browser-client";

type Message = { role: "user" | "assistant"; text: string };

type CollectionChatProps =
  | { kind: "Bookmarks"; summary: string; onResults: (count: number | null) => void };

export function CollectionChat(props: CollectionChatProps) {
  const { kind } = props;
  const [open, setOpen] = useState(false);
  const [model, setModel] = useState("");
  const [draft, setDraft] = useState("");
  const [messages, setMessages] = useState<Message[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState("");

  const send = async () => {
    const question = draft.trim();
    if (!question || busy) return;
    const next = [...messages, { role: "user" as const, text: question }];
    setMessages(next);
    setDraft("");
    setBusy(true);
    setError("");
    const transcript = messages
      .map((message) => `${message.role === "user" ? "User" : "Assistant"}: ${message.text}`).join("\n\n").slice(-3500);
    try {
      props.onResults(null);
      const answer = await askBookmarks(question, transcript, model);
      props.onResults(answer.resultCount);
      const reply = answer.text;
      setMessages([...next, { role: "assistant", text: reply }]);
    } catch (reason) {
      setError(reason instanceof Error ? reason.message : String(reason));
    } finally {
      setBusy(false);
    }
  };

  return (
    <>
      <Button id={`${kind.toLowerCase()}-chat-toggle`} className="fixed bottom-4 right-4 z-30 shadow-lg" onClick={() => setOpen((value) => !value)}>
        <Bot aria-hidden className="size-4" /> Ask about {kind}
      </Button>
      {open ? (
        <section id={`${kind.toLowerCase()}-chat`} aria-label={`Chat about ${kind}`} className="fixed bottom-16 right-4 z-30 flex h-[min(32rem,75vh)] w-[min(24rem,calc(100vw-2rem))] flex-col overflow-hidden rounded-xl border border-zinc-700 bg-zinc-950 shadow-2xl">
          <header className="flex items-center justify-between border-b border-zinc-800 px-3 py-2">
            <h2 className="text-sm font-medium">Ask about {kind}</h2>
            <button aria-label="Close chat" className="rounded p-1 text-zinc-400 hover:bg-zinc-800" onClick={() => setOpen(false)}><X className="size-4" /></button>
          </header>
            <div id={`${kind.toLowerCase()}-chat-model-row`} className="flex max-h-[55%] shrink-0 flex-col border-b border-zinc-800 px-3 py-2">
              <label id={`${kind.toLowerCase()}-chat-model-label`} htmlFor={`${kind.toLowerCase()}-chat-model-button`} className="mb-1 block text-xs text-zinc-400">
                Model
              </label>
              <ModelPicker id={`${kind.toLowerCase()}-chat-model`} value={model} onChange={setModel} />
              <p id="bookmarks-chat-summary" className="mt-2 text-xs tabular-nums text-zinc-400" aria-live="polite">
                {props.summary}
              </p>
            </div>
          <div className="flex-1 space-y-3 overflow-y-auto p-3" aria-live="polite">
            {messages.length === 0 ? <p className="text-xs text-zinc-500">Ask a question about your saved {kind.toLowerCase()}.</p> : null}
            {messages.map((message, index) => <p key={index} className={`whitespace-pre-wrap rounded-lg p-2 text-sm ${message.role === "user" ? "ml-6 bg-sky-950 text-sky-100" : "mr-6 bg-zinc-900 text-zinc-200"}`}>{message.text}</p>)}
            {busy ? <p className="flex items-center gap-2 text-xs text-zinc-400"><LoaderCircle className="size-4 animate-spin" /> Thinking…</p> : null}
            {error ? <p role="alert" className="text-xs text-amber-300">{error}</p> : null}
          </div>
          <form className="flex gap-2 border-t border-zinc-800 p-2" onSubmit={(event) => { event.preventDefault(); void send(); }}>
            <textarea aria-label="Your question" rows={2} value={draft} onChange={(event) => setDraft(event.target.value)} onKeyDown={(event) => { if (event.key === "Enter" && !event.shiftKey) { event.preventDefault(); void send(); } }} placeholder={`Ask about ${kind.toLowerCase()}…`} className="min-w-0 flex-1 resize-none rounded-md border border-zinc-700 bg-zinc-900 px-2 py-1.5 text-sm outline-none focus:border-sky-500" />
            <Button id="send-question-button" type="submit" variant="primary" disabled={!draft.trim() || busy} aria-label="Send question"><Send className="size-4" /></Button>
          </form>
        </section>
      ) : null}
    </>
  );
}
