# Hivetty shell integration for bash (Git Bash / MSYS2 / WSL).
# Loaded via --init-file, so emulate login-shell startup first.
if [ -z "$__hivetty_loaded" ]; then
  __hivetty_loaded=1
  [ -r /etc/profile ] && . /etc/profile
  if [ -r ~/.bash_profile ]; then . ~/.bash_profile
  elif [ -r ~/.bash_login ]; then . ~/.bash_login
  elif [ -r ~/.profile ]; then . ~/.profile
  elif [ -r ~/.bashrc ]; then . ~/.bashrc
  fi

  __hivetty_ec=0
  __hivetty_last_hist=$(HISTTIMEFORMAT= builtin history 1 | awk '{print $1}')

  # The workspace's Claude Code / Codex account can change while this shell is open: Hivetty
  # rewrites $HIVETTY_ACCOUNT_ENV (NAME=value lines, empty = unset). Re-read at each prompt and
  # right before claude / codex start.
  __hivetty_acct_file=
  if [ -n "$HIVETTY_ACCOUNT_ENV" ]; then
    __hivetty_acct_file=$HIVETTY_ACCOUNT_ENV
    command -v cygpath >/dev/null 2>&1 && __hivetty_acct_file=$(cygpath -u "$HIVETTY_ACCOUNT_ENV")
  fi
  __hivetty_accounts() {
    [ -n "$__hivetty_acct_file" ] && [ -r "$__hivetty_acct_file" ] || return 0
    local l n v mark cur
    while IFS= read -r l || [ -n "$l" ]; do
      l=${l%$'\r'}
      n=${l%%=*}; v=${l#*=}
      case "$n" in CLAUDE_CONFIG_DIR|CODEX_HOME) ;; *) continue ;; esac
      mark=__hivetty_acct_$n
      cur=${!n-}
      # set by hand since Hivetty last set it: leave it alone
      if [ -n "${!mark+x}" ] && [ "$cur" != "${!mark}" ]; then continue; fi
      if [ -n "$v" ]; then export "$n=$v"; else unset "$n"; fi
      printf -v "$mark" '%s' "$v"
    done < "$__hivetty_acct_file"
    return 0
  }
  if [ -n "$__hivetty_acct_file" ]; then
    type -t claude 2>/dev/null | grep -qE 'function|alias' || claude() { __hivetty_accounts; command claude "$@"; }
    type -t codex 2>/dev/null | grep -qE 'function|alias' || codex() { __hivetty_accounts; command codex "$@"; }
  fi

  __hivetty_pre() { __hivetty_ec=$?; }
  __hivetty_post() {
    __hivetty_accounts
    local h
    h=$(HISTTIMEFORMAT= builtin history 1 | awk '{print $1}')
    if [ "$h" != "$__hivetty_last_hist" ]; then
      printf '\e]133;D;%s\a' "$__hivetty_ec"
      __hivetty_last_hist=$h
    fi
    local p=${PWD//%/%25}; p=${p// /%20}
    printf '\e]7;file://%s%s\a' "${HOSTNAME:-localhost}" "$p"
    case "$PS1" in
      *'133;A'*) ;;
      *) PS1='\[\e]133;A\a\]'"$PS1"'\[\e]133;B\a\]' ;;
    esac
  }
  PS0=$'\e]133;C\a'
  PROMPT_COMMAND="__hivetty_pre${PROMPT_COMMAND:+;$PROMPT_COMMAND};__hivetty_post"
fi
