# Read by the scripts beside it: runs pensum_backup.py, given on standard input, in a container without a network.
#   python <docker options> -- <arguments of the program>
PYTHON=python@sha256:168d3a5d10f2152f8e8d77b6843ac82c22a846cfefeef7afdf9aa630404e82a7
python() {
  options=
  while [ "$1" != -- ]; do
    options="$options $1"
    shift
  done
  shift
  case $options in *--network*) ;; *) options="$options --network none" ;; esac
  # The options hold no spaces of their own.
  # shellcheck disable=SC2086
  docker run -i --rm -u 1000:1000 $options "$PYTHON" python - "$@"
}
