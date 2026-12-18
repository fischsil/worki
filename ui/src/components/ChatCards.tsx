import clsx from "clsx";
import { CircleAlert, MessageCircleQuestion, ShieldQuestion } from "lucide-react";
import { type ReactNode, useEffect, useRef, useState } from "react";

import { api, type ChatQuestion, errorMessage, type PermissionAnswer, type SessionInfo } from "../lib/api";
import { canAutoFocus, useNarrow } from "../lib/narrow";
import { riskOf } from "../lib/risk";
import { Button, ErrorText } from "./ui";
import { type Permission } from "./ChatView";
import { summary, ToolInput } from "./ChatTools";

export function useAnswer(session: SessionInfo, request: Permission) {
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const answer = async (a: PermissionAnswer) => {
    setBusy(true);
    setError(null);
    try {
      await api.answerChatPermission(session.id, request.key, a);
    } catch (e) {
      setError(errorMessage(e));
      setBusy(false);
    }
  };
  return { busy, error, answer };
}

export function PermissionCard({ request, session }: { request: Permission; session: SessionInfo }) {
  if (request.questions.length > 0) return <QuestionCard request={request} session={session} />;
  return <AllowCard request={request} session={session} />;
}

function Card({ icon, title, children }: { icon: ReactNode; title: ReactNode; children: ReactNode }) {
  return (
    <div className="flex flex-col gap-2.5 rounded-lg border border-accent/40 bg-elevated p-3 shadow-sm">
      <div className="flex items-center gap-2 fs-chat font-medium">
        <span className="text-accent">{icon}</span>
        {title}
      </div>
      {children}
    </div>
  );
}

function AllowCard({ request, session }: { request: Permission; session: SessionInfo }) {
  const { busy, error, answer } = useAnswer(session, request);
  const plan = request.tool === "ExitPlanMode";
  const allow = useRef<HTMLButtonElement>(null);
  const narrow = useNarrow();
  const risk = plan ? null : riskOf(request.tool, request.input);
  useEffect(() => {
    if (canAutoFocus()) allow.current?.focus();
  }, []);
  const size = clsx(narrow && "h-10 flex-1");
  return (
    <Card
      icon={<ShieldQuestion size={14} />}
      title={plan ? "Ready to start on this plan?" : `Allow ${request.tool}?`}
    >
      {!plan && (
        <span className="truncate font-mono fs-chat-xs text-muted">
          {summary(request.tool, request.input, session.worktreePath)}
        </span>
      )}
      <ToolInput name={request.tool} input={request.input} />
      {risk && (
        <div className="flex items-start gap-2 rounded-md border border-removed/35 bg-removed/10 px-2.5 py-2 fs-chat-xs text-removed">
          <CircleAlert size={13} className="mt-px shrink-0" />
          {risk}
        </div>
      )}
      <div className="flex gap-2">
        {risk ? (
          <HoldButton className={clsx("h-7 px-3 text-[13px]", size)} disabled={busy} onDone={() => answer({ kind: "allow" })}>
            Hold to allow
          </HoldButton>
        ) : (
          <Button ref={allow} variant="primary" className={size} disabled={busy} onClick={() => answer({ kind: "allow" })}>
            {plan ? "Start" : "Allow"}
          </Button>
        )}
        <Button className={size} disabled={busy} onClick={() => answer({ kind: "deny", message: null })}>
          {plan ? "Keep planning" : "Deny"}
        </Button>
      </div>
      <ErrorText>{error}</ErrorText>
    </Card>
  );
}

const HOLD_MS = 1000;

/** A button that acts only after it is held down, against a slip of the thumb. */
function HoldButton({
  className,
  disabled,
  onDone,
  children,
}: {
  className: string;
  disabled: boolean;
  onDone: () => void;
  children: ReactNode;
}) {
  const [holding, setHolding] = useState(false);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const release = () => {
    if (timer.current) clearTimeout(timer.current);
    timer.current = null;
    setHolding(false);
  };
  useEffect(() => release, []);
  return (
    <button
      disabled={disabled}
      onPointerDown={(e) => {
        e.preventDefault();
        setHolding(true);
        timer.current = setTimeout(() => {
          release();
          onDone();
        }, HOLD_MS);
      }}
      onPointerUp={release}
      onPointerLeave={release}
      onPointerCancel={release}
      onContextMenu={(e) => e.preventDefault()}
      className={clsx(
        "relative touch-none overflow-hidden rounded-md bg-elevated font-medium select-none disabled:opacity-50",
        className,
      )}
    >
      <span
        className="absolute inset-y-0 left-0 bg-accent/45"
        style={{ width: holding ? "100%" : "0%", transition: holding ? `width ${HOLD_MS}ms linear` : "none" }}
      />
      <span className="relative">{children}</span>
    </button>
  );
}

function QuestionCard({ request, session }: { request: Permission; session: SessionInfo }) {
  const { busy, error, answer } = useAnswer(session, request);
  const [picked, setPicked] = useState<Record<string, string[]>>({});
  const [other, setOther] = useState<Record<string, string>>({});
  const value = (q: ChatQuestion) => [...(picked[q.question] ?? []), ...(other[q.question]?.trim() ? [other[q.question].trim()] : [])];
  const complete = request.questions.every((q) => value(q).length > 0);
  const submit = (answers = Object.fromEntries(request.questions.map((q) => [q.question, value(q).join(", ")]))) =>
    answer({ kind: "answers", answers });

  const choose = (q: ChatQuestion, label: string) => {
    if (!q.multiSelect && request.questions.length === 1) {
      submit({ [q.question]: label });
      return;
    }
    setPicked((p) => {
      const now = p[q.question] ?? [];
      const next = q.multiSelect ? (now.includes(label) ? now.filter((l) => l !== label) : [...now, label]) : [label];
      return { ...p, [q.question]: next };
    });
  };

  return (
    <Card icon={<MessageCircleQuestion size={14} />} title={request.questions.length === 1 ? request.questions[0].question : "Questions"}>
      {request.questions.map((q) => (
        <div key={q.question} className="flex flex-col gap-1.5">
          {request.questions.length > 1 && <span className="fs-chat-xs font-medium">{q.question}</span>}
          <div className="flex flex-col gap-1">
            {q.options.map((o) => {
              const on = picked[q.question]?.includes(o.label);
              return (
                <button
                  key={o.label}
                  disabled={busy}
                  onClick={() => choose(q, o.label)}
                  className={clsx(
                    "flex flex-col rounded-md border px-2.5 py-1.5 text-left hover:bg-hover",
                    on ? "border-accent bg-accent/10" : "border-line",
                  )}
                >
                  <span className="fs-chat">{o.label}</span>
                  {o.description && <span className="fs-chat-xs text-muted">{o.description}</span>}
                </button>
              );
            })}
            <input
              value={other[q.question] ?? ""}
              onChange={(e) => setOther((o) => ({ ...o, [q.question]: e.target.value }))}
              onKeyDown={(e) => e.key === "Enter" && complete && submit()}
              placeholder="Something else…"
              disabled={busy}
              className="h-8 rounded-md border border-line bg-panel px-2.5 fs-chat focus:border-accent focus:outline-none"
            />
          </div>
        </div>
      ))}
      <div className="flex gap-2">
        {(request.questions.length > 1 || request.questions.some((q) => q.multiSelect) || Object.values(other).some((o) => o.trim())) && (
          <Button variant="primary" disabled={busy || !complete} onClick={() => submit()}>
            Answer
          </Button>
        )}
        <Button variant="ghost" disabled={busy} onClick={() => answer({ kind: "deny", message: "The user skipped the question." })}>
          Skip
        </Button>
      </div>
      <ErrorText>{error}</ErrorText>
    </Card>
  );
}
