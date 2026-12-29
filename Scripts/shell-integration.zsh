# Trimdeck Zsh Integration
#
# Source this file from your ~/.zshrc for:
#   1. Instant OSC 7 working-directory reporting on every prompt.
#   2. Automatic OSC 9 "command finished" notifications for long-running commands
#      (configurable via TRIMDECK_NOTIFY_THRESHOLD, default: 15 seconds).
#
# Usage in ~/.zshrc:
#   source /path/to/trimdeck/Scripts/shell-integration.zsh

# Only activate in interactive shells running inside Trimdeck.
[[ -o interactive ]] || return
[[ "${TERM_PROGRAM:-}" == "Trimdeck" ]] || return

# Minimum command duration (seconds) before emitting a completion alert.
# Set to 0 to disable command-done notifications.
: "${TRIMDECK_NOTIFY_THRESHOLD:=15}"

__trimdeck_cmd_start=""
__trimdeck_last_cmd=""

__trimdeck_emit_osc7() {
    local LC_ALL=C
    local encoded_pwd=""
    local ch
    local i
    for (( i = 1; i <= ${#PWD}; i++ )); do
        ch="${PWD[i]}"
        case "$ch" in
            [A-Za-z0-9._~/-])
                encoded_pwd+="$ch"
                ;;
            *)
                encoded_pwd+=$(printf '%%%02X' "'$ch")
                ;;
        esac
    done
    printf '\e]7;file://%s%s\a' "${HOST:-localhost}" "$encoded_pwd"
}

__trimdeck_preexec() {
    __trimdeck_cmd_start="$SECONDS"
    __trimdeck_last_cmd="$1"
}

__trimdeck_precmd() {
    local exit_code=$?
    __trimdeck_emit_osc7

    if (( TRIMDECK_NOTIFY_THRESHOLD > 0 )) && [[ -n "$__trimdeck_cmd_start" ]]; then
        local elapsed=$(( SECONDS - __trimdeck_cmd_start ))
        if (( elapsed >= TRIMDECK_NOTIFY_THRESHOLD )); then
            local cmd_summary="${__trimdeck_last_cmd%%$'\n'*}"
            cmd_summary="${cmd_summary//[[:cntrl:]]/ }"
            cmd_summary="${cmd_summary:0:48}"
            if (( exit_code == 0 )); then
                printf '\e]9;Done (%ds): %s\a' "$elapsed" "$cmd_summary"
            else
                printf '\e]9;Failed (%d, %ds): %s\a' "$exit_code" "$elapsed" "$cmd_summary"
            fi
        fi
    fi

    __trimdeck_cmd_start=""
    __trimdeck_last_cmd=""
}

autoload -Uz add-zsh-hook
add-zsh-hook preexec __trimdeck_preexec
add-zsh-hook precmd __trimdeck_precmd

# Emit initial CWD immediately when sourced.
__trimdeck_emit_osc7
