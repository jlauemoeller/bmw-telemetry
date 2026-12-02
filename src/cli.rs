use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(version, about, long_about = None)]
pub struct Cli {
    /// Write received events to JSON files in the current working directory.
    #[arg(short, long)]
    pub capture: bool,

    /// Print additional tracing messages
    #[arg(short, long, global = true)]
    pub verbose: bool,

    /// The VIN number of the connected car.
    #[arg(long, action = clap::ArgAction::Set)]
    pub vin: String,

    #[command(subcommand)]
    pub command: Option<Commands>,
}

#[derive(Subcommand)]
pub enum Commands {
    /// Stream data from the CarData API.
    Stream,
}
