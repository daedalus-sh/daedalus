ALTER TABLE "node_tokens" DROP CONSTRAINT IF EXISTS "node_tokens_node_id_nodes_id_fk";--> statement-breakpoint
ALTER TABLE "aoe_clients" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "aoe_games" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "aoe_names" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "aoe_ops" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "league_frames" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "league_games" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "league_latest" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "nodes" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "runner_jobs" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
ALTER TABLE "runners" DISABLE ROW LEVEL SECURITY;--> statement-breakpoint
DROP TABLE "aoe_clients" CASCADE;--> statement-breakpoint
DROP TABLE "aoe_games" CASCADE;--> statement-breakpoint
DROP TABLE "aoe_names" CASCADE;--> statement-breakpoint
DROP TABLE "aoe_ops" CASCADE;--> statement-breakpoint
DROP TABLE "league_frames" CASCADE;--> statement-breakpoint
DROP TABLE "league_games" CASCADE;--> statement-breakpoint
DROP TABLE "league_latest" CASCADE;--> statement-breakpoint
DROP TABLE "nodes" CASCADE;--> statement-breakpoint
DROP TABLE "runner_jobs" CASCADE;--> statement-breakpoint
DROP TABLE "runners" CASCADE;
