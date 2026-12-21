import { useState, type FormEvent } from "react";
import { Bot, Pencil, Play, Trash2, X } from "lucide-react";
import type { AgentAccess, AgentAutonomy } from "@type/browser";
import { Button } from "@/components/Button";
import { EmptyState } from "@/components/EmptyState";
import { IconButton } from "@/components/IconButton";
import { accessSummary } from "@/lib/agent-access";
import { autonomyLabel } from "@/lib/agent-autonomy";
import { cn } from "@/lib/cn";
import {
  deletePromptTemplate,
  loadSavedPrompts,
  savePromptTemplate,
  snapshotAccess,
  type PromptTemplate,
} from "./agent-prompt-library";
import { inputClassName } from "./agent-styles";

type Props = {
  id: string;
  page?: boolean;
  aiBlocked: boolean;
  access: AgentAccess;
  onPrefill: (prompt: string, options?: { autonomy?: AgentAutonomy; access?: AgentAccess }) => void;
  onLaunch: (prompt: string, options?: { autonomy?: AgentAutonomy; access?: AgentAccess }) => void;
};

type TemplateOptions = { autonomy?: AgentAutonomy; access?: AgentAccess };

function templateOptions(item: PromptTemplate): TemplateOptions | undefined {
  const options: TemplateOptions = {
    ...(item.autonomy ? { autonomy: item.autonomy } : {}),
    ...(item.access ? { access: item.access } : {}),
  };
  return options.autonomy || options.access ? options : undefined;
}

type TemplateCardProps = {
  cardId: string;
  item: PromptTemplate;
  onPrefill: (prompt: string, options?: TemplateOptions) => void;
  onLaunch: (prompt: string, options?: TemplateOptions) => void;
  onDelete?: (id: string) => void;
  onEdit: (item: PromptTemplate) => void;
};

function TemplateCard({ cardId, item, onPrefill, onLaunch, onDelete, onEdit }: TemplateCardProps) {
  const options = templateOptions(item);
  return (
    <article
      id={cardId}
      className="flex flex-col gap-1.5 rounded-lg bg-zinc-900/70 p-3 ring-1 ring-zinc-800 transition-colors hover:ring-zinc-700"
    >
      <div id={`${cardId}-header`} className="flex items-start justify-between gap-2">
        <div id={`${cardId}-heading`} className="flex min-w-0 flex-1 items-center gap-1.5 pt-0.5">
          <h3 id={`${cardId}-title`} className="truncate text-xs font-semibold text-zinc-100">
            {item.title}
          </h3>
          {item.autonomy ? (
            <span
              id={`${cardId}-autonomy`}
              className="inline-flex shrink-0 items-center rounded bg-zinc-800/80 px-1.5 py-0.5 text-[10px] text-zinc-400 ring-1 ring-zinc-700/80"
            >
              {autonomyLabel(item.autonomy)}
            </span>
          ) : null}
        </div>
        <div id={`${cardId}-actions`} className="flex shrink-0 items-center gap-1.5">
          <Button id={`${cardId}-fill`} size="xs" variant="secondary" onClick={() => onPrefill(item.prompt, options)}>
            Fill
          </Button>
          <Button
            id={`${cardId}-run`}
            size="xs"
            variant="primary"
            onClick={() => onLaunch(item.prompt, options)}
          >
            <Play id={`${cardId}-run-icon`} className="size-3" aria-hidden />
            Run
          </Button>
          <IconButton
            id={`${cardId}-edit`}
            label={`Edit ${item.title}`}
            className="size-6"
            onClick={() => onEdit(item)}
          >
            <Pencil id={`${cardId}-edit-icon`} aria-hidden />
          </IconButton>
          {onDelete ? (
            <IconButton
              id={`${cardId}-delete`}
              label={`Delete ${item.title}`}
              className="size-6 text-zinc-500 hover:bg-red-950/60 hover:text-red-400"
              onClick={() => onDelete(item.id)}
            >
              <Trash2 id={`${cardId}-delete-icon`} aria-hidden />
            </IconButton>
          ) : null}
        </div>
      </div>
      <p id={`${cardId}-desc`} className="line-clamp-2 text-[11px] leading-relaxed text-zinc-400">
        {item.description || item.prompt}
      </p>
      {item.access ? (
        <p id={`${cardId}-access`} className="truncate text-[10px] text-zinc-500" title={accessSummary(item.access)}>
          {accessSummary(item.access)}
        </p>
      ) : null}
    </article>
  );
}

/** Saved prompts for an empty chat. Scope lives under the composer. */
export function AgentLaunchpad({
  id,
  page = false,
  aiBlocked,
  access,
  onPrefill,
  onLaunch,
}: Props) {
  const [savedPrompts, setSavedPrompts] = useState<PromptTemplate[]>(() => loadSavedPrompts());
  const [showForm, setShowForm] = useState(false);
  const [editing, setEditing] = useState<PromptTemplate>();
  const [draftTitle, setDraftTitle] = useState("");
  const [draftPrompt, setDraftPrompt] = useState("");
  const [draftAutonomy, setDraftAutonomy] = useState<"" | AgentAutonomy>("");

  if (aiBlocked) {
    return (
      <section id={id} aria-label="Mission launchpad" className={cn("bg-zinc-950 py-6", page && "mx-auto w-full max-w-[968px]")}>
        <EmptyState
          id={`${id}-blocked`}
          icon={Bot}
          title="Not allowed on this site."
          hint="The agent won't take questions or screenshots of this page."
        />
      </section>
    );
  }

  const openForm = (item?: PromptTemplate) => {
    setEditing(item);
    setDraftTitle(item?.title ?? "");
    setDraftPrompt(item?.prompt ?? "");
    setDraftAutonomy(item?.autonomy ?? "");
    setShowForm(true);
  };

  const permissions = editing ? editing.access : access;
  const permissionLabel = permissions ? accessSummary(permissions) : "Use chat permissions";

  const handleSaveTemplate = (event: FormEvent) => {
    event.preventDefault();
    const title = draftTitle.trim();
    const prompt = draftPrompt.trim();
    if (!title || !prompt) {
      return;
    }
    const savedAccess = snapshotAccess(permissions);
    const next = savePromptTemplate({
      id: editing?.id,
      title,
      category: editing?.category ?? "Custom",
      prompt,
      description: editing?.description ?? "",
      ...(draftAutonomy ? { autonomy: draftAutonomy } : {}),
      ...(savedAccess ? { access: savedAccess } : {}),
    });
    setSavedPrompts(next);
    setShowForm(false);
  };

  const handleDeleteTemplate = (templateId: string) => {
    if (editing?.id === templateId) setShowForm(false);
    setSavedPrompts(deletePromptTemplate(templateId));
  };

  return (
    <section
      id={id}
      aria-label="Mission launchpad"
      className={cn("flex flex-col gap-4 bg-zinc-950 py-3", page && "mx-auto w-full max-w-[968px] py-5")}
    >
      {/* Custom Saved Prompts */}
      <div id={`${id}-custom`} className="flex flex-col gap-2.5">
        <div id={`${id}-custom-header`} className="flex items-center justify-between gap-2">
          <div id={`${id}-custom-heading`} className="flex items-center gap-1.5">
            <h2 id={`${id}-custom-title`} className="text-xs font-semibold text-zinc-200">
              Custom Saved Prompts
            </h2>
            <span id={`${id}-custom-count`} className="text-[11px] text-zinc-500">
              {savedPrompts.length}
            </span>
          </div>
          <Button
            id={`${id}-custom-toggle`}
            size="xs"
            variant={showForm ? "ghost" : "secondary"}
            onClick={() => showForm ? setShowForm(false) : openForm()}
          >
            {showForm ? (
              <>
                <X id={`${id}-custom-toggle-close-icon`} className="size-3" aria-hidden />
                Close
              </>
            ) : (
              "+ Save template"
            )}
          </Button>
        </div>

        {showForm ? (
          <form
            id={`${id}-custom-form`}
            key={editing?.id ?? "new"}
            onSubmit={handleSaveTemplate}
            className="flex flex-col gap-2 rounded-lg bg-zinc-900/70 p-3 ring-1 ring-zinc-800"
          >
            <input
              id={`${id}-custom-form-title`}
              autoFocus
              type="text"
              className={cn(inputClassName, "h-8 text-xs")}
              placeholder="Template title (e.g. Daily PR Triage)"
              value={draftTitle}
              onChange={(event) => setDraftTitle(event.target.value)}
            />
            <textarea
              id={`${id}-custom-form-prompt`}
              rows={3}
              className={cn(inputClassName, "min-h-16 resize-y text-xs")}
              placeholder="Prompt instructions for the agent…"
              value={draftPrompt}
              onChange={(event) => setDraftPrompt(event.target.value)}
            />
            <div id={`${id}-custom-form-row`} className="flex flex-wrap items-center justify-between gap-2">
              <select
                id={`${id}-custom-form-autonomy`}
                aria-label="Optional autonomy"
                className={cn(inputClassName, "h-7 w-40 py-1 text-xs")}
                value={draftAutonomy}
                onChange={(event) => setDraftAutonomy(event.target.value as "" | AgentAutonomy)}
              >
                <option id={`${id}-custom-form-autonomy-default`} value="">
                  Default autonomy
                </option>
                <option id={`${id}-custom-form-autonomy-ask`} value="ask">
                  Ask
                </option>
                <option id={`${id}-custom-form-autonomy-auto`} value="auto">
                  Auto
                </option>
                <option id={`${id}-custom-form-autonomy-full`} value="full">
                  Full auto
                </option>
              </select>
              <p id={`${id}-custom-form-access`} className="min-w-0 flex-1 truncate text-[10px] text-zinc-500" title={permissionLabel}>
                Permissions: {permissionLabel}
              </p>
              <div id={`${id}-custom-form-actions`} className="flex items-center gap-1.5">
                <Button
                  id={`${id}-custom-form-cancel`}
                  size="xs"
                  variant="ghost"
                  onClick={() => setShowForm(false)}
                >
                  Cancel
                </Button>
                <Button
                  id={`${id}-custom-form-save`}
                  type="submit"
                  size="xs"
                  variant="primary"
                  disabled={!draftTitle.trim() || !draftPrompt.trim()}
                >
                  {editing ? "Save changes" : "Save"}
                </Button>
              </div>
            </div>
          </form>
        ) : null}

        {savedPrompts.length > 0 ? (
          <div
            id={`${id}-custom-grid`}
            className={cn("grid gap-2.5", page ? "grid-cols-1 sm:grid-cols-2 lg:grid-cols-3" : "grid-cols-1")}
          >
            {savedPrompts.map((item) => (
              <TemplateCard
                key={item.id}
                cardId={`${id}-custom-card-${item.id}`}
                item={item}
                onPrefill={onPrefill}
                onLaunch={onLaunch}
                onDelete={handleDeleteTemplate}
                onEdit={openForm}
              />
            ))}
          </div>
        ) : (
          <p
            id={`${id}-custom-empty`}
            className="rounded-lg bg-zinc-900/70 px-3 py-3 text-xs text-zinc-500 ring-1 ring-zinc-800"
          >
            Save recurring browser workflows here for one-click fill or launch.
          </p>
        )}
      </div>
    </section>
  );
}
