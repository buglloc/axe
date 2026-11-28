// This file is part of the uutils coreutils package.
//
// For the full copyright and license information, please view the LICENSE
// file that was distributed with this source code.

use std::env;
use std::ffi::OsString;
use std::io::Write;

use clap::{Arg, ArgAction, Command};

use uucore::display::{OsWrite, print_all_env_vars, print_all_env_vars_quoted};
use uucore::error::{UResult, USimpleError};
use uucore::i18n::get_ctype_encoding;
use uucore::line_ending::LineEnding;
use uucore::quoting_style::{
    QuotingStyle, escape_name, parser as qs_parser, quoting_style_or_tty_env,
};
use uucore::{format_usage, translate};

static OPT_NULL: &str = "null";
static ARG_VARIABLES: &str = "variables";

#[uucore::main(no_signals)]
pub fn uumain(args: impl uucore::Args) -> UResult<()> {
    let matches = uucore::clap_localization::handle_clap_result_with_exit_code(uu_app(), args, 2)?;

    let variables = matches.get_many::<OsString>(ARG_VARIABLES);

    let maybe_quoting_style = quoting_style_or_tty_env(
        matches
            .get_one::<String>(qs_parser::QUOTING_STYLE)
            .and_then(QuotingStyle::parse),
    );

    let separator = LineEnding::from_zero_flag(matches.get_flag(OPT_NULL));

    let Some(variables) = variables else {
        if let Some(quoting_style) = maybe_quoting_style {
            print_all_env_vars_quoted(
                std::io::stdout(),
                separator,
                quoting_style,
                get_ctype_encoding(),
            )
            .map_err(output_error)?;
        } else {
            print_all_env_vars(std::io::stdout(), separator).map_err(output_error)?;
        }
        std::io::stdout().flush().map_err(output_error)?;
        return Ok(());
    };

    let mut error_found = false;
    let ctype = get_ctype_encoding();
    for env_var in variables {
        // we silently ignore a=b as variable but we trigger an error
        if env_var.as_encoded_bytes().contains(&b'=') {
            error_found = true;
            continue;
        }
        if let Some(var) = env::var_os(env_var) {
            let mut stdout = std::io::stdout().lock();

            let var = if let Some(qs) = maybe_quoting_style {
                escape_name(&var, qs, ctype)
            } else {
                var
            };

            stdout.write_all_os(&var).map_err(output_error)?;
            write!(stdout, "{separator}").map_err(output_error)?;
        } else {
            error_found = true;
        }
    }
    std::io::stdout().flush().map_err(output_error)?;

    if error_found { Err(1.into()) } else { Ok(()) }
}

fn output_error(error: std::io::Error) -> Box<dyn uucore::error::UError> {
    USimpleError::new(2, error.to_string())
}

pub fn uu_app() -> Command {
    let cmd = Command::new("printenv")
        .version(uucore::crate_version!())
        .about(translate!("printenv-about"))
        .override_usage(format_usage(&translate!("printenv-usage")))
        .infer_long_args(true);
    uucore::clap_localization::configure_localized_command(cmd)
        .arg(
            Arg::new(OPT_NULL)
                .short('0')
                .long(OPT_NULL)
                .help(translate!("printenv-help-null"))
                .action(ArgAction::SetTrue),
        )
        .arg(qs_parser::clap_quoting_argument())
        .arg(
            Arg::new(ARG_VARIABLES)
                .action(ArgAction::Append)
                .value_parser(clap::value_parser!(OsString))
                .num_args(1..),
        )
}
