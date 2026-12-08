CREATE TABLE "aoe_clients" (
	"node_id" text PRIMARY KEY NOT NULL,
	"at" timestamp with time zone NOT NULL,
	"body" jsonb
);
--> statement-breakpoint
CREATE TABLE "aoe_games" (
	"key" text PRIMARY KEY NOT NULL,
	"node_id" text,
	"started_at" timestamp with time zone,
	"ended_at" timestamp with time zone,
	"updated_at" timestamp with time zone DEFAULT now() NOT NULL,
	"lobby" jsonb,
	"status" jsonb,
	"summary" jsonb DEFAULT '{}'::jsonb NOT NULL,
	"ops" integer DEFAULT 0 NOT NULL
);
--> statement-breakpoint
CREATE TABLE "aoe_names" (
	"kind" text NOT NULL,
	"id" integer NOT NULL,
	"name" text NOT NULL,
	"at" timestamp with time zone DEFAULT now() NOT NULL,
	CONSTRAINT "aoe_names_kind_id_pk" PRIMARY KEY("kind","id")
);
--> statement-breakpoint
CREATE TABLE "aoe_ops" (
	"key" text NOT NULL,
	"first" integer NOT NULL,
	"count" integer NOT NULL,
	"ops" jsonb NOT NULL
);
--> statement-breakpoint
ALTER TABLE "aoe_ops" ADD CONSTRAINT "aoe_ops_key_aoe_games_key_fk" FOREIGN KEY ("key") REFERENCES "public"."aoe_games"("key") ON DELETE cascade ON UPDATE no action;--> statement-breakpoint
CREATE INDEX "aoe_games_recent" ON "aoe_games" USING btree ("started_at");--> statement-breakpoint
CREATE UNIQUE INDEX "aoe_ops_first" ON "aoe_ops" USING btree ("key","first");