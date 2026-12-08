CREATE TABLE "league_frames" (
	"game_id" bigint NOT NULL,
	"n" integer NOT NULL,
	"at" timestamp with time zone NOT NULL,
	"kind" text NOT NULL,
	"key" text NOT NULL,
	"game_time" real,
	"full" boolean NOT NULL,
	"body" jsonb
);
--> statement-breakpoint
CREATE TABLE "league_games" (
	"game_id" bigint PRIMARY KEY NOT NULL,
	"node_id" text,
	"started_at" timestamp with time zone,
	"ended_at" timestamp with time zone,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"summary" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"champ_select" jsonb,
	"session" jsonb,
	"live" jsonb,
	"eog" jsonb,
	"detail" jsonb,
	"timeline" jsonb,
	"frames" integer DEFAULT 0 NOT NULL
);
--> statement-breakpoint
CREATE TABLE "league_latest" (
	"node_id" text NOT NULL,
	"kind" text NOT NULL,
	"key" text NOT NULL,
	"seq" bigint NOT NULL,
	"at" timestamp with time zone NOT NULL,
	"body" jsonb
);
--> statement-breakpoint
ALTER TABLE "league_frames" ADD CONSTRAINT "league_frames_game_id_league_games_game_id_fk" FOREIGN KEY ("game_id") REFERENCES "public"."league_games"("game_id") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE UNIQUE INDEX "league_frames_n" ON "league_frames" USING btree ("game_id","n");--> statement-breakpoint
CREATE INDEX "league_frames_key" ON "league_frames" USING btree ("game_id","kind","key");--> statement-breakpoint
CREATE INDEX "league_games_recent" ON "league_games" USING btree ("started_at");--> statement-breakpoint
CREATE UNIQUE INDEX "league_latest_key" ON "league_latest" USING btree ("node_id","kind","key");