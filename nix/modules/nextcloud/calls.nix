# Home › Files reads Nextcloud's serverinfo through the modules reader (D19),
# asked under its published name (it answers its trusted domains alone),
# with the dashboard's serverinfo token.
{
  fleet.daedalus.calls.nextcloud = {
    services.nextcloud = {
      published = true;
      keys = [ "NEXTCLOUD_KEY" ];
      auth = {
        kind = "header";
        name = "nc-token";
      };
      headers.ocs-apirequest = "true";
    };
    calls.info = {
      service = "nextcloud";
      path = "/ocs/v2.php/apps/serverinfo/api/v1/info?format=json";
      fields = [
        "/ocs/data/nextcloud/system/version"
        "/ocs/data/nextcloud/system/freespace"
        "/ocs/data/nextcloud/system/memcache.distributed"
        "/ocs/data/nextcloud/storage/num_users"
        "/ocs/data/nextcloud/storage/num_disabled_users"
        "/ocs/data/nextcloud/storage/num_files"
        "/ocs/data/nextcloud/storage/num_storages"
        "/ocs/data/nextcloud/shares/num_shares"
        "/ocs/data/nextcloud/shares/num_shares_link"
        "/ocs/data/nextcloud/shares/num_shares_link_no_password"
        "/ocs/data/nextcloud/shares/num_shares_user"
        "/ocs/data/nextcloud/shares/num_shares_groups"
        "/ocs/data/nextcloud/shares/num_shares_mail"
        "/ocs/data/server/php/version"
        "/ocs/data/server/php/opcache/opcache_statistics/opcache_hit_rate"
        "/ocs/data/server/database/type"
        "/ocs/data/server/database/version"
        "/ocs/data/server/database/size"
        "/ocs/data/activeUsers/last5minutes"
        "/ocs/data/activeUsers/last1hour"
        "/ocs/data/activeUsers/last24hours"
        "/ocs/data/activeUsers/last7days"
      ];
    };
  };
}
