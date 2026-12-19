# The TV tabs read their services through the modules reader (D19):
# Jellyfin on the reader's bridge; Bazarr, Subgen, NZBGet and qBittorrent
# over its private link into the VPN exit's namespace. qBittorrent is read
# behind a login: the reader posts the user and password to it once per
# read, and sends the session cookie it answers with its GETs.
{
  fleet.daedalus.calls.tv = {
    services = {
      jellyfin = {
        keys = [ "JELLYFIN_API_KEY" ];
        # The only scheme Jellyfin 12 keeps.
        auth = {
          kind = "template";
          name = "authorization";
          template = ''MediaBrowser Token="{key}"'';
        };
      };
      bazarr = {
        exit = true;
        keys = [ "BAZARR_API_KEY" ];
        auth = {
          kind = "header";
          name = "x-api-key";
        };
      };
      subgen.exit = true;
      nzbget.exit = true;
      qbittorrent = {
        exit = true;
        keys = [
          "QBT_USER"
          "QBT_PASS"
        ];
        auth = {
          kind = "form-login";
          path = "/api/v2/auth/login";
          user = "username";
          password = "password";
          cookie = "SID";
        };
      };
    };
    calls = {
      jellyfin-info = {
        service = "jellyfin";
        path = "/System/Info";
        fields = [
          "/Version"
          "/ServerName"
          "/HasPendingRestart"
        ];
      };
      jellyfin-counts = {
        service = "jellyfin";
        path = "/Items/Counts";
        fields = [
          "/MovieCount"
          "/SeriesCount"
          "/EpisodeCount"
        ];
      };
      jellyfin-sessions = {
        service = "jellyfin";
        path = "/Sessions";
        fields = [
          "/*/UserName"
          "/*/DeviceName"
          "/*/NowPlayingItem/Name"
          "/*/NowPlayingItem/SeriesName"
          "/*/NowPlayingItem/RunTimeTicks"
          "/*/PlayState/PositionTicks"
          "/*/PlayState/IsPaused"
          "/*/PlayState/PlayMethod"
        ];
      };
      jellyfin-users = {
        service = "jellyfin";
        path = "/Users";
        fields = [
          "/*/Name"
          "/*/LastActivityDate"
          "/*/LastLoginDate"
        ];
      };
      bazarr-status = {
        service = "bazarr";
        path = "/api/system/status";
        fields = [
          "/data/bazarr_version"
          "/data/sonarr_version"
          "/data/radarr_version"
        ];
      };
      bazarr-episodes = {
        service = "bazarr";
        path = "/api/episodes/wanted";
        fields = [ "/total" ];
      };
      bazarr-movies = {
        service = "bazarr";
        path = "/api/movies/wanted";
        fields = [ "/total" ];
      };
      bazarr-providers = {
        service = "bazarr";
        path = "/api/providers";
        fields = [
          "/data/*/name"
          "/data/*/status"
          "/data/*/retry"
        ];
      };
      subgen-status = {
        service = "subgen";
        path = "/status";
        fields = [ "/version" ];
      };
      nzbget-version = {
        service = "nzbget";
        path = "/jsonrpc/version";
        fields = [ "/result" ];
      };
      nzbget-status = {
        service = "nzbget";
        path = "/jsonrpc/status";
        fields = [
          "/result/DownloadRate"
          "/result/RemainingSizeMB"
          "/result/DownloadedSizeMB"
          "/result/MonthSizeMB"
          "/result/DaySizeMB"
          "/result/DownloadPaused"
          "/result/ServerStandBy"
          "/result/UpTimeSec"
          "/result/DownloadTimeSec"
          "/result/FreeDiskSpaceMB"
          "/result/NewsServers/*/ID"
          "/result/NewsServers/*/Active"
        ];
      };
      nzbget-groups = {
        service = "nzbget";
        path = "/jsonrpc/listgroups";
        fields = [
          "/result/*/NZBName"
          "/result/*/FileSizeMB"
          "/result/*/RemainingSizeMB"
        ];
      };
      qbittorrent-version = {
        service = "qbittorrent";
        path = "/api/v2/app/version";
        text = 64;
      };
      qbittorrent-torrents = {
        service = "qbittorrent";
        path = "/api/v2/torrents/info";
        fields = [
          "/*/name"
          "/*/progress"
          "/*/state"
          "/*/dlspeed"
          "/*/upspeed"
          "/*/eta"
          "/*/size"
          "/*/ratio"
        ];
      };
      qbittorrent-transfer = {
        service = "qbittorrent";
        path = "/api/v2/transfer/info";
        fields = [
          "/dl_info_speed"
          "/up_info_speed"
          "/dl_info_data"
          "/up_info_data"
          "/connection_status"
        ];
      };
      qbittorrent-maindata = {
        service = "qbittorrent";
        path = "/api/v2/sync/maindata";
        fields = [ "/server_state/free_space_on_disk" ];
      };
    };
  };
}
