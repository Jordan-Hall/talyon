# Sourced by the deploy scripts after asking Coolify to restart a service.
#
#   ensure_new_image <server> <image:tag> <container name filter> <coolify service id>
#
# Coolify can answer "Service restarting request queued." and never restart
# (desk and watcher, 22 Nov 2026), leaving the old image running. Wait up to a
# minute for the container to run the new image; if it does not, recreate the
# service from the compose file Coolify keeps on the server.
ensure_new_image() {
  local server="$1" image="$2" filter="$3" service="$4"
  ssh "$server" "want=\$(sudo docker image inspect -f '{{.Id}}' $image)
    for i in \$(seq 1 20); do
      have=\$(sudo docker inspect -f '{{.Image}}' \$(sudo docker ps -q --filter name=$filter) 2>/dev/null | head -1)
      [ \"\$have\" = \"\$want\" ] && { echo '$filter running the new image'; exit 0; }
      sleep 3
    done
    echo 'Coolify did not restart $filter; recreating it from its compose file'
    sudo docker compose -f /data/coolify/services/$service/docker-compose.yml --project-directory /data/coolify/services/$service -p $service up -d --force-recreate"
}
