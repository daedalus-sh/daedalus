CREATE TABLE "runner_jobs" (
	"id" bigint PRIMARY KEY NOT NULL,
	"repo" text NOT NULL,
	"run_id" bigint NOT NULL,
	"name" text NOT NULL,
	"workflow" text,
	"labels" jsonb NOT NULL,
	"status" text NOT NULL,
	"conclusion" text,
	"runner_name" text,
	"html_url" text,
	"queued_at" timestamp with time zone NOT NULL,
	"started_at" timestamp with time zone,
	"completed_at" timestamp with time zone,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "runner_jobs_status_check" CHECK ("runner_jobs"."status" IN ('queued', 'in_progress', 'completed'))
);
--> statement-breakpoint
CREATE TABLE "runners" (
	"name" text PRIMARY KEY NOT NULL,
	"node_id" text NOT NULL,
	"repo" text NOT NULL,
	"labels" jsonb NOT NULL,
	"github_id" bigint NOT NULL,
	"state" text NOT NULL,
	"job_id" bigint,
	"outcome" text,
	"version" text,
	"created_at" timestamp with time zone DEFAULT now() NOT NULL,
	"ended_at" timestamp with time zone,
	CONSTRAINT "runners_state_check" CHECK ("runners"."state" IN ('starting', 'up', 'ended'))
);
--> statement-breakpoint
CREATE INDEX "runner_jobs_status" ON "runner_jobs" USING btree ("status","queued_at");--> statement-breakpoint
CREATE INDEX "runners_state" ON "runners" USING btree ("state");--> statement-breakpoint
CREATE INDEX "runners_recent" ON "runners" USING btree ("created_at");