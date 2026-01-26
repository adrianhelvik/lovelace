//! Signal graph inspector for debugging audio topology.
//!
//! Usage: cargo run --bin debug_graph -- "<lovelace code>"

use lovelace::{AudioConfig, VM, compile, hir, parser::Parser};
use lovelace::debug::{print_divider, wrap_synth};

fn main() {
    let args: Vec<String> = std::env::args().collect();

    if args.len() < 2 {
        eprintln!("Usage: {} \"<lovelace code>\"", args[0]);
        eprintln!();
        eprintln!("Examples:");
        eprintln!("  {} 'saw(440hz) -> lpf(1000hz)'", args[0]);
        eprintln!("  {} 'synth S = saw(440hz) -> lpf(1000hz); ...'", args[0]);
        std::process::exit(1);
    }

    let code_arg = &args[1];

    // Determine if input is a simple synth expression or full code
    let source = if code_arg.contains("play(") || code_arg.contains("song ") {
        code_arg.clone()
    } else {
        wrap_synth(code_arg)
    };

    println!();
    print_divider(70);
    println!("SIGNAL GRAPH: {}", code_arg);
    print_divider(70);

    // Parse
    let parse_result = Parser::parse(&source);
    if !parse_result.errors.is_empty() {
        eprintln!("Parse errors:");
        for e in &parse_result.errors {
            eprintln!("  {:?}", e);
        }
        std::process::exit(1);
    }
    let ast = match parse_result.ast {
        Some(ast) => ast,
        None => {
            eprintln!("Failed to parse program");
            std::process::exit(1);
        }
    };

    // Lower to HIR
    let mut lower_ctx = hir::lower::LowerCtx::new();
    let hir_program = match lower_ctx.lower_program(&ast) {
        Ok(hir) => hir,
        Err(errs) => {
            eprintln!("Resolution errors:");
            for e in &errs {
                eprintln!("  {:?}", e);
            }
            std::process::exit(1);
        }
    };

    // Compile
    let chunk = match compile(&hir_program) {
        Ok(c) => c,
        Err(e) => {
            eprintln!("Compile error: {}", e);
            std::process::exit(1);
        }
    };

    // Create VM with audio
    let audio_config = AudioConfig {
        sample_rate: 44100.0,
        block_size: 256,
        channels: 1,
        max_voices: 64,
    };
    let mut vm = VM::new().with_audio(audio_config);

    // Run to set up signal graph
    if let Err(e) = vm.run(&chunk) {
        eprintln!("Runtime error: {}", e);
        std::process::exit(1);
    }

    // Inspect the audio graph
    if let Some(audio) = &vm.audio {
        let graph = &audio.graph;

        let node_ids: Vec<_> = graph.node_ids().collect();
        let node_count = node_ids.len();
        let connections = graph.connections();

        println!();
        println!("Nodes ({}):", node_count);

        // Build a set of nodes that have inputs
        let mut nodes_with_inputs = std::collections::HashSet::new();
        for (_, to) in &connections {
            nodes_with_inputs.insert(to.0);
        }

        // Build a set of nodes that are connected to something
        let mut connected_as_source = std::collections::HashSet::new();
        for (from, _) in &connections {
            connected_as_source.insert(from.0);
        }

        for &id in &node_ids {
            let node = match graph.get_node(id) {
                Some(n) => n,
                None => continue,
            };

            let name = node.processor.debug_name();
            let input_count = node.inputs.len();

            let is_output = graph.output_node() == Some(id);

            let status = if is_output {
                "OUTPUT"
            } else if input_count == 0 && !code_arg.contains("sine") && !code_arg.contains("saw") && !code_arg.contains("triangle") && !code_arg.contains("square") && !code_arg.contains("noise") {
                // Source nodes (oscillators) have no inputs
                "source"
            } else {
                "active"
            };

            // Check for potential issues
            let mut warnings = Vec::new();

            // Filter without inputs is suspicious
            if (name.contains("pf") || name.contains("Lpf") || name.contains("Hpf") || name.contains("Svf") || name.contains("Bpf") || name.contains("Ladder"))
                && input_count == 0
            {
                warnings.push("NO INPUTS");
            }

            // Nodes that aren't connected to anything
            if !is_output && !connected_as_source.contains(&id.0) && input_count > 0 {
                warnings.push("DEAD END");
            }

            let warning_str = if warnings.is_empty() {
                String::new()
            } else {
                format!("  [!] {}", warnings.join(", "))
            };

            println!(
                "  [{:>2}] {:16} inputs: {}  state: {}{}",
                id.0, name, input_count, status, warning_str
            );
        }

        // Show connections
        println!();
        println!("Connections ({}):", connections.len());

        if connections.is_empty() {
            println!("  (none)");
        } else {
            for (from, to) in &connections {
                let from_name = graph.get_node(*from)
                    .map(|n| n.processor.debug_name())
                    .unwrap_or("?");
                let to_name = graph.get_node(*to)
                    .map(|n| n.processor.debug_name())
                    .unwrap_or("?");

                println!(
                    "  [{:>2}] {} -> [{:>2}] {}",
                    from.0, from_name, to.0, to_name
                );
            }
        }

        // Summary and warnings
        println!();
        print_divider(70);

        // Check for common issues
        let mut issues = Vec::new();

        // Check if any filters have no inputs
        for &id in &node_ids {
            if let Some(node) = graph.get_node(id) {
                let name = node.processor.debug_name();
                if (name.contains("Lpf") || name.contains("Hpf") || name.contains("Filter"))
                    && node.inputs.is_empty()
                {
                    issues.push(format!(
                        "Node [{}] {} has no input connections!",
                        id.0, name
                    ));
                }
            }
        }

        // Check for disconnected chains
        if let Some(output_id) = graph.output_node() {
            // Check if output has inputs
            if let Some(output_node) = graph.get_node(output_id) {
                if output_node.inputs.is_empty() && node_count > 1 {
                    issues.push("Output node has no inputs - signal chain may be disconnected".to_string());
                }
            }
        }

        // Check if Arrow syntax created filter without connection
        if code_arg.contains("->") && issues.iter().any(|i| i.contains("no input")) {
            issues.push("Filter appears disconnected from signal chain - Arrow (->) may not be connecting properly".to_string());
        }

        if issues.is_empty() {
            println!("Summary: Graph appears correctly connected");
        } else {
            println!("WARNINGS:");
            for issue in &issues {
                println!("  [!] {}", issue);
            }
        }

        print_divider(70);
    } else {
        println!();
        println!("No audio engine initialized.");
        print_divider(70);
    }

    println!();
}
