//! Fixed metric expressions. App names come from the validated scope.
//! Both windows expand from the same list so a chart cannot select a
//! different container from its gauge.
type Queries = &'static [(&'static str, &'static str)];
pub(crate) struct ResourceQueries {
    pub current: Queries,
    pub history: Queries,
}
macro_rules! resources {
    ($($key:literal => $container:literal),+ $(,)? $(; $($extra:expr),+)?) => {
        ResourceQueries{
            current:&[$(
                (concat!($key,"Cpu"),concat!("rate(container_cpu_usage_seconds_total{name=\"",$container,"\"}[5m])")),
                (concat!($key,"CpuLimit"),concat!("container_cpu_limit_cores{name=\"",$container,"\"}")),
                (concat!($key,"Memory"),concat!("container_memory_usage_bytes{name=\"",$container,"\"}")),
                (concat!($key,"MemoryLimit"),concat!("container_memory_limit_bytes{name=\"",$container,"\"}")),
                (concat!($key,"Pids"),concat!("container_pids{name=\"",$container,"\"}")),
                (concat!($key,"PidsLimit"),concat!("container_pids_limit{name=\"",$container,"\"}")),
                (concat!($key,"Oom"),concat!("container_oom_kills_total{name=\"",$container,"\"}")),
            )+ $($($extra,)+)?],
            history:&[$(
                (concat!($key,"Cpu"),concat!("rate(container_cpu_usage_seconds_total{name=\"",$container,"\"}[5m])")),
                (concat!($key,"Memory"),concat!("container_memory_usage_bytes{name=\"",$container,"\"}")),
            )+],
        }
    };
}
pub(crate) const MATRIX: ResourceQueries = resources!(
    "synapse"=>"matrix-synapse",
    "whatsapp"=>"matrix-whatsapp",
    "linkedin"=>"matrix-linkedin",
);
pub(crate) const APP: ResourceQueries = resources!("app"=>"app-@scope");
pub(crate) const APP_PG: ResourceQueries =
    resources!("app"=>"app-@scope";("dbSize",r#"pg_database_size_bytes{datname="@scope"}"#));
pub(crate) const PROTON: ResourceQueries = resources!("proton"=>"proton-bridge");

pub(crate) const HERMES: ResourceQueries = resources!("hermes"=>"hermes-agent";
 ("containerUp",r#"container_up{name="hermes-agent"}"#),
 ("healthy",r#"max_over_time(gatus_results_endpoint_success{name="hermes-agent"}[3m])"#)
);
