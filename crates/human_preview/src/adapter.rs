//! Bevy adapter for the session state machine: per-frame facts in, actions out.
//!
//! One system drives the machine with reload, build, window, and file facts,
//! then executes the returned actions: recipe submission through
//! [`EcsBackend`], console reports through [`ConsoleAndFile`], and the
//! screenshot spawn/save/retry loop.
use crate::{
    app::PreviewConfig,
    camera::Orbit,
    inspection::InspectionSettings,
    queries::{CaptureHuman, PreviewHumanQuery},
    session::{
        Action, Exit, SessionConfig, SessionEvent, SessionStateMachine, TickFacts,
        ports::{HumanBackend, ReportSink, SessionResult},
        reports::{AnimationFacts, BuildFacts, CaptureReport, RigFacts},
    },
};
use bevy::{
    ecs::system::SystemParam,
    prelude::*,
    render::{
        render_resource::TextureFormat,
        view::screenshot::{Screenshot, ScreenshotCaptured, save_to_disk},
    },
};
use bevy_human::{
    HumanActive, HumanAnimation, HumanBuildState, HumanPackageRegistry, HumanPart, HumanRecipe,
    HumanRequest, HumanSkinning, HumanStage,
    bevy_human_hair::{HairKind, HairMaterial},
    human_core::{
        ContentDigest,
        recipe::{Animation, RootMotion, Skinning},
    },
};
use std::{path::Path, time::Instant};

/// Wraps the pure state machine and its configuration for the Bevy app.
#[derive(Resource)]
pub struct Session {
    pub machine: SessionStateMachine,
    pub cfg: SessionConfig,
}

#[derive(Resource)]
pub(crate) struct CaptureTarget(pub Handle<Image>);

#[derive(SystemParam)]
pub(crate) struct CaptureDetails<'w, 's> {
    pub inspection: Res<'w, InspectionSettings>,
    pub registry: Res<'w, HumanPackageRegistry>,
    pub adapter: Option<Res<'w, bevy::render::renderer::RenderAdapterInfo>>,
    pub target: Option<Res<'w, CaptureTarget>>,
    pub hair_view: Option<Res<'w, bevy_human::bevy_human_hair::HairView>>,
    pub samples: Query<'w, 's, &'static bevy::render::view::Msaa, With<Camera3d>>,
    pub hair:
        Query<'w, 's, (&'static HumanPart, &'static Mesh3d), With<MeshMaterial3d<HairMaterial>>>,
    pub meshes: Res<'w, Assets<Mesh>>,
    pub stages: Query<'w, 's, &'static HumanStage>,
    #[cfg(feature = "hair-motion")]
    pub wind: Option<Res<'w, bevy_human::HumanWind>>,
}

/// Collects per-frame facts, drives the state machine, and executes actions.
#[allow(clippy::too_many_arguments)]
pub(crate) fn session_drive(
    mut commands: Commands,
    cfg: Res<PreviewConfig>,
    input: Res<ButtonInput<KeyCode>>,
    mut session: ResMut<Session>,
    human: PreviewHumanQuery,
    roots: Query<Entity, With<HumanRequest>>,
    capture_human: Query<CaptureHuman>,
    meshes: Query<&Mesh3d, With<HumanPart>>,
    assets: Res<Assets<Mesh>>,
    camera: Query<&Orbit, With<Camera3d>>,
    windows: Query<&Window>,
    details: CaptureDetails,
    mut exit: MessageWriter<AppExit>,
) {
    // Inspection errors print to the console when they appear or change.
    if let Some(error) = details.inspection.error.as_deref() {
        if !session.machine.reported() || details.inspection.is_changed() {
            eprintln!("{error}");
        }
        session.machine.mark_reported();
    }

    let now = Instant::now();
    let mtime = std::fs::metadata(&cfg.path)
        .and_then(|metadata| metadata.modified())
        .ok();
    let Session {
        machine,
        cfg: session_cfg,
    } = &mut *session;
    let mut pending = Vec::new();
    pending.extend(machine.on_event(session_cfg, now, SessionEvent::FileModified(mtime)));
    if input.just_pressed(KeyCode::F5) {
        pending.extend(machine.on_event(session_cfg, now, SessionEvent::ReloadRequested));
    }

    let inspection_error = details.inspection.error.is_some();
    let lod_ready = cfg.lod.is_none_or(|level| {
        cfg.screenshot.is_none()
            || capture_human
                .iter()
                .any(|(.., lod, _, _)| lod.is_some_and(|s| s.active == level))
    });
    // A picture shows the human with all of its details.
    let lod_ready = lod_ready && details.stages.iter().all(|s| *s == HumanStage::Complete);
    // The solver of moving hair takes some frames to prepare.
    #[cfg(feature = "hair-motion")]
    let lod_ready = lod_ready
        && !capture_human
            .iter()
            .any(|(.., motion)| motion == Some(&bevy_human::HumanHairMotionStatus::Pending));
    let ready = human
        .iter()
        .any(|(state, _, _, _)| matches!(state, HumanBuildState::Ready))
        && !inspection_error
        && lod_ready;
    let ready_active = human
        .iter()
        .any(|(state, active, _, _)| matches!(state, HumanBuildState::Ready) && active.is_some())
        && !inspection_error
        && lod_ready;
    let failure = if inspection_error {
        None
    } else {
        human.iter().find_map(|(state, _, _, _)| match state {
            HumanBuildState::Failed(error) => Some(error.to_string()),
            _ => None,
        })
    };
    let window_matches = windows.iter().any(|window| {
        window.resolution.physical_width() == machine.image_width()
            && window.resolution.physical_height() == machine.image_height()
    });
    let capture_saved = cfg.screenshot.as_ref().is_some_and(|path| {
        path.metadata()
            .and_then(|metadata| metadata.modified())
            .is_ok_and(|modified| {
                machine
                    .capture_started()
                    .is_some_and(|started| modified >= started)
            })
    });
    let facts = TickFacts {
        ready,
        ready_active,
        failed: failure.is_some() || inspection_error,
        failure,
        window_matches,
        capture_saved,
    };
    pending.extend(machine.on_event(session_cfg, now, SessionEvent::Tick(facts)));

    execute_actions(
        &mut commands,
        &cfg,
        &details,
        &human,
        &capture_human,
        &meshes,
        &assets,
        &camera,
        &roots,
        &mut session,
        pending,
        &mut exit,
    );
}

#[allow(clippy::too_many_arguments)]
fn execute_actions(
    commands: &mut Commands,
    cfg: &PreviewConfig,
    details: &CaptureDetails,
    human: &PreviewHumanQuery,
    capture_human: &Query<CaptureHuman>,
    meshes: &Query<&Mesh3d, With<HumanPart>>,
    assets: &Assets<Mesh>,
    camera: &Query<&Orbit, With<Camera3d>>,
    roots: &Query<Entity, With<HumanRequest>>,
    session: &mut Session,
    actions: Vec<Action>,
    exit: &mut MessageWriter<AppExit>,
) {
    for action in actions {
        match action {
            Action::SubmitRecipe => {
                let root = roots.iter().next();
                submit_recipe(commands, cfg, root, session);
            }
            Action::RequestCapture { path, epoch } => {
                let Some(target) = details.target.as_ref() else {
                    eprintln!("screenshot render target is absent");
                    exit.write(AppExit::error());
                    return;
                };
                let mut save = save_to_disk(path);
                commands.spawn(Screenshot::image(target.0.clone())).observe(
                    move |captured: On<ScreenshotCaptured>, mut session: ResMut<Session>| {
                        let width = captured.image.width();
                        let height = captured.image.height();
                        let coverage = coverage(&captured.image);
                        let Session { machine, cfg } = &mut *session;
                        let actions = machine.on_event(
                            cfg,
                            Instant::now(),
                            SessionEvent::Captured {
                                epoch,
                                width,
                                height,
                                coverage,
                            },
                        );
                        let save_now = actions
                            .iter()
                            .any(|action| matches!(action, Action::SaveCapture));
                        for action in actions {
                            if let Action::CaptureCompleted {
                                width,
                                height,
                                coverage,
                            } = action
                            {
                                println!(
                                    "screenshot: {}x{} coverage {:.4}",
                                    width, height, coverage
                                );
                            }
                        }
                        // An unready render target can return a blank frame.
                        // Keep the previous file until a real frame is available.
                        if save_now {
                            save(captured);
                        }
                    },
                );
            }
            Action::ReportReady => report_ready(human, meshes, assets, &cfg.path),
            Action::ReportFailed(error) => ConsoleAndFile.console_failed(&error, &cfg.path),
            Action::RetryCapture => eprintln!("rendered frame is not ready; retrying capture"),
            Action::CaptureCompleted { .. } | Action::SaveCapture => {}
            Action::CaptureRejected {
                width,
                height,
                coverage,
            } => eprintln!(
                "screenshot is blank or does not match the window: {width}x{height} coverage {coverage:.4}"
            ),
            Action::CaptureTimedOut => eprintln!("preview screenshot timed out"),
            Action::WriteCaptureReport => {
                let result = write_capture_report(cfg, details, capture_human, camera, session);
                if let Err(error) = &result {
                    eprintln!("cannot write screenshot report: {error}");
                }
                let follow = session
                    .machine
                    .note_report_result(result.map_err(|error| error.to_string()));
                execute_actions(
                    commands,
                    cfg,
                    details,
                    human,
                    capture_human,
                    meshes,
                    assets,
                    camera,
                    roots,
                    session,
                    follow,
                    exit,
                );
            }
            Action::Exit(code) => {
                match code {
                    Exit::Success => exit.write(AppExit::Success),
                    Exit::Failure => exit.write(AppExit::error()),
                };
            }
        }
    }
}

/// Submits recipes into the Bevy ECS world.
pub struct EcsBackend<'a, 'w, 's> {
    commands: &'a mut Commands<'w, 's>,
    root: Option<Entity>,
}

impl HumanBackend for EcsBackend<'_, '_, '_> {
    fn submit(&mut self, recipe: HumanRecipe) -> SessionResult<()> {
        let request = HumanRequest::from_recipe(recipe);
        if let Some(root) = self.root {
            self.commands.entity(root).insert(request);
        } else {
            self.commands
                .spawn((request, Transform::IDENTITY, Visibility::Visible));
        }
        Ok(())
    }
}

/// Console and sidecar file reports.
pub struct ConsoleAndFile;

impl ReportSink for ConsoleAndFile {
    fn console_ready(&self, facts: &BuildFacts, recipe_path: &Path) {
        println!("logical_vertices: {}", facts.logical_vertices);
        println!("render_vertices: {}", facts.render_vertices);
        println!("triangles: {}", facts.triangles);
        println!(
            "bounds_min: {} {} {}",
            facts.bounds_min[0], facts.bounds_min[1], facts.bounds_min[2]
        );
        println!(
            "bounds_max: {} {} {}",
            facts.bounds_max[0], facts.bounds_max[1], facts.bounds_max[2]
        );
        println!("bounds_finite: {}", facts.bounds_finite);
        println!("bounds_nonempty: {}", facts.bounds_nonempty);
        println!("visible_min_y: {}", facts.visible_min_y);
        println!("positions_finite: {}", facts.positions_finite);
        if let Some(rig) = &facts.rig {
            println!("rig_joints: {}", rig.joints);
            println!("rig_canonical_joints: {}", rig.canonical_joints);
            println!("rig_bind_pose_max_error: {:.9}", rig.bind_pose_max_error);
            println!(
                "rig_gpu4_max_discarded_weight: {:.9}",
                rig.gpu4_max_discarded_weight
            );
            println!(
                "rig_attachment_skin_vertices: {}",
                rig.attachment_skin_vertices
            );
        }
        println!("position_digest: {}", facts.position_digest);
        if let Some(animation) = &facts.animation {
            println!("animation_clip: {}", animation.clip_id);
            println!("animation_variant: {}", animation.variant);
            println!("animation_time: {:.6}", animation.time);
            println!("animation_duration: {:.6}", animation.duration);
            println!("animation_root_motion: {}", animation.root_motion);
        }
        println!("installed: true");
        println!("recipe: {}", recipe_path.display());
    }

    fn console_failed(&self, error: &str, recipe_path: &Path) {
        eprintln!("{error}");
        println!("installed: false");
        println!("recipe: {}", recipe_path.display());
    }

    fn json_capture(&self, path: &Path, report: &CaptureReport) -> SessionResult<()> {
        // Round-trip through Value so keys sort like the original json! report.
        let value = serde_json::to_value(report)?;
        std::fs::write(path, serde_json::to_string_pretty(&value)? + "\n")?;
        Ok(())
    }
}

fn submit_recipe(
    commands: &mut Commands,
    cfg: &PreviewConfig,
    root: Option<Entity>,
    session: &mut Session,
) {
    let text = match std::fs::read_to_string(&session.cfg.recipe_path) {
        Ok(text) => text,
        Err(error) => {
            let message = format!("cannot read recipe: {error}");
            session.machine.note_parse_result(Some(message.clone()));
            eprintln!("{message}");
            return;
        }
    };
    match HumanRecipe::from_json(&text) {
        Ok(recipe) => {
            let mut recipe = recipe.into_recipe();
            #[cfg(not(feature = "cloth-motion"))]
            if recipe.physics.cloth.enabled {
                warn!(
                    "Moving garments need the cloth-motion feature. The preview will use skinning."
                );
            }
            #[cfg(not(feature = "hair-motion"))]
            let hair = recipe.hair.as_ref().is_some_and(|hair| hair.motion);
            #[cfg(not(feature = "hair-motion"))]
            if hair || recipe.beard.as_ref().is_some_and(|beard| beard.motion) {
                warn!("Moving hair needs the hair-motion feature. The preview will use skinning.");
            }
            if let Some(asset) = &cfg.animation_override {
                if recipe.rig.is_none() {
                    let message = "--animation requires a rigged recipe".to_string();
                    session.machine.note_parse_result(Some(message.clone()));
                    eprintln!("{message}");
                    return;
                }
                let mut animation = recipe.pose.animation.take().unwrap_or(Animation {
                    asset: asset.clone(),
                    time_seconds: 0.0,
                    speed: 1.0,
                    looping: true,
                    root_motion: RootMotion::InPlace,
                });
                animation.asset = asset.clone();
                recipe.pose.animation = Some(animation);
            }
            if let Some(animation) = recipe.pose.animation.as_mut() {
                if let Some(time) = cfg.time_override {
                    animation.time_seconds = time.max(0.0) as f64;
                }
                if let Some(speed) = cfg.speed_override {
                    animation.speed = speed.max(0.0) as f64;
                }
                if let Some(root_motion) = cfg.root_motion_override {
                    animation.root_motion = root_motion;
                }
            } else if cfg.time_override.is_some()
                || cfg.speed_override.is_some()
                || cfg.root_motion_override.is_some()
            {
                let message = "playback options require an animation in the recipe".to_string();
                session.machine.note_parse_result(Some(message.clone()));
                eprintln!("{message}");
                return;
            }
            session.machine.note_parse_result(None);
            let mut backend = EcsBackend { commands, root };
            if let Err(error) = backend.submit(recipe) {
                session.machine.note_parse_result(Some(error.to_string()));
                eprintln!("{error}");
            }
        }
        Err(error) => {
            session.machine.note_parse_result(Some(error.to_string()));
            eprintln!("{error}");
        }
    }
}

fn report_ready(
    human: &PreviewHumanQuery,
    meshes: &Query<&Mesh3d, With<HumanPart>>,
    assets: &Assets<Mesh>,
    path: &Path,
) {
    let Some((HumanBuildState::Ready, Some(active), skinning, animation)) = human.iter().next()
    else {
        return;
    };
    let facts = build_facts(active, skinning, animation, meshes, assets);
    ConsoleAndFile.console_ready(&facts, path);
}

fn build_facts(
    active: &HumanActive,
    skinning: Option<&HumanSkinning>,
    animation: Option<&HumanAnimation>,
    meshes: &Query<&Mesh3d, With<HumanPart>>,
    assets: &Assets<Mesh>,
) -> BuildFacts {
    let finite = meshes.iter().all(|mesh| {
        assets.get(&mesh.0).is_some_and(|mesh| {
            finite_attribute(mesh, Mesh::ATTRIBUTE_POSITION)
                && finite_attribute(mesh, Mesh::ATTRIBUTE_NORMAL)
        })
    });
    let bounds = active.rest_bounds;
    BuildFacts {
        logical_vertices: active.logical_vertices,
        render_vertices: active.render_vertices,
        triangles: active.triangles,
        bounds_min: bounds.min.to_array(),
        bounds_max: bounds.max.to_array(),
        bounds_finite: bounds.min.is_finite() && bounds.max.is_finite(),
        bounds_nonempty: bounds.min.cmplt(bounds.max).any(),
        visible_min_y: active.visible_min_y,
        positions_finite: finite,
        position_digest: active.position_digest.to_string(),
        rig: skinning.map(|skinning| RigFacts {
            joints: skinning.joints,
            canonical_joints: skinning.canonical_joints,
            bind_pose_max_error: skinning.bind_pose_max_error,
            gpu4_max_discarded_weight: skinning.gpu4_max_discarded_weight,
            attachment_skin_vertices: skinning.attachment_skin_vertices,
        }),
        animation: animation.map(|animation| AnimationFacts {
            clip_id: animation.clip.id.to_string(),
            variant: animation.clip.variant.as_str().to_string(),
            time: animation.playback.time,
            duration: animation.clip.duration,
            root_motion: match animation.playback.root_motion {
                RootMotion::InPlace => "in_place",
                RootMotion::Preserve => "preserve",
                RootMotion::Extract => "extract",
            },
        }),
    }
}

#[allow(clippy::too_many_arguments)]
fn write_capture_report(
    cfg: &PreviewConfig,
    details: &CaptureDetails,
    human: &Query<CaptureHuman>,
    camera: &Query<&Orbit, With<Camera3d>>,
    session: &Session,
) -> SessionResult<()> {
    let Some((_, active, request, diagnostics, skinning, lod, inspection, _motion)) =
        human.iter().next()
    else {
        return Err("active capture metadata is absent".into());
    };
    let (Some(active), HumanRequest::Recipe(recipe), Some(diagnostics)) =
        (active, request, diagnostics)
    else {
        return Err("active capture metadata is absent".into());
    };
    let packages = details
        .registry
        .manifests()
        .filter(|manifest| {
            recipe
                .packages
                .iter()
                .any(|pin| pin.id == manifest.id && pin.revision == manifest.revision)
        })
        .map(|manifest| {
            serde_json::json!({
                "id": manifest.id,
                "revision": manifest.revision,
                "digest": manifest.content_digest.to_string(),
            })
        })
        .collect::<Vec<_>>();
    let checked = recipe.clone().validate()?;
    let hair = |kind| {
        hair_report(
            &checked,
            kind,
            inspection,
            details,
            #[cfg(feature = "hair-motion")]
            _motion,
        )
    };
    let report = CaptureReport {
        release: env!("CARGO_PKG_VERSION"),
        recipe_path: cfg.path.clone(),
        recipe_id: serde_json::to_value(&recipe.id)?,
        recipe_digest: ContentDigest::of(recipe.clone().validate()?.canonical_json()?.as_bytes())
            .to_string(),
        packages: serde_json::to_value(packages)?,
        view: format!("{:?}", cfg.view),
        lighting: format!("{:?}", cfg.lighting).to_ascii_lowercase(),
        light_yaw: cfg.light_yaw,
        lod: format!("{:?}", lod.map(|state| state.active).unwrap_or_default()),
        material_maps: cfg!(feature = "material-maps"),
        msaa: details.samples.iter().next().map_or(1, |m| m.samples()),
        hair_view: details
            .hair_view
            .as_deref()
            .copied()
            .unwrap_or_default()
            .name()
            .into(),
        hair: hair(HairKind::Scalp),
        beard: hair(HairKind::Beard),
        gaze_target: cfg.gaze_target,
        blink_seed: cfg.blink_seed,
        mode: format!("{:?}", details.inspection.mode),
        selected_part: details.inspection.selected.clone(),
        isolate: details.inspection.isolate,
        rig: serde_json::to_value(&recipe.rig)?,
        animation: serde_json::to_value(&recipe.pose.animation)?,
        animation_adapter_version: serde_json::to_value(
            bevy_human::human_core::animation::ANIMATION_ADAPTER_VERSION,
        )?,
        skinning: serde_json::to_value(skinning.map(|skinning| {
            serde_json::json!({
                "mode": skinning.mode.map(|mode| match mode {
                    Skinning::CpuFull => "cpu_full",
                    Skinning::Gpu4 => "gpu4",
                }),
                "joints": skinning.joints,
                "canonical_joints": skinning.canonical_joints,
                "bind_pose_max_error": skinning.bind_pose_max_error,
                "gpu4_max_discarded_weight": skinning.gpu4_max_discarded_weight,
                "gpu4_total_discarded_weight": skinning.gpu4_total_discarded_weight,
                "attachment_skin_vertices": skinning.attachment_skin_vertices,
            })
        }))?,
        os: std::env::consts::OS,
        build_profile: if cfg!(debug_assertions) {
            "debug"
        } else {
            "release"
        },
        adapter: details.adapter.as_ref().map(|adapter| adapter.name.clone()),
        backend: details
            .adapter
            .as_ref()
            .map(|adapter| format!("{:?}", adapter.backend)),
        resolution: [
            session.machine.image_width(),
            session.machine.image_height(),
        ],
        build_key: active.build_key.to_string(),
        position_digest: active.position_digest.to_string(),
        logical_vertices: serde_json::to_value(active.logical_vertices)?,
        render_vertices: serde_json::to_value(active.render_vertices)?,
        triangles: serde_json::to_value(active.triangles)?,
        bounds: serde_json::to_value(active.rest_bounds)?,
        material_warnings: serde_json::to_value(&diagnostics.warnings)?,
        capture_target: "texture",
        capture_attempts: session.machine.capture_attempts(),
        camera: camera.iter().next().map(|orbit| {
            serde_json::json!({
                "focus": orbit.focus,
                "distance": orbit.distance,
                "yaw_rad": orbit.yaw,
                "pitch_rad": orbit.pitch,
            })
        }),
    };
    let path = cfg
        .screenshot
        .as_ref()
        .ok_or("capture path absent")?
        .with_extension("json");
    ConsoleAndFile.json_capture(&path, &report)?;
    Ok(())
}

/// The hair or the beard with the values that its builder used, and what the frame shows of it.
fn hair_report(
    recipe: &bevy_human::human_core::recipe::ValidatedRecipe,
    kind: HairKind,
    inspection: Option<&bevy_human::HumanInspection>,
    details: &CaptureDetails,
    #[cfg(feature = "hair-motion")] motion: Option<&bevy_human::HumanHairMotionStatus>,
) -> serde_json::Value {
    use bevy_human::bevy_human_hair;
    let Some(spec) = recipe.hair_of(kind) else {
        return serde_json::Value::Null;
    };
    let own = match kind {
        HairKind::Scalp => spec.style.name(),
        HairKind::Beard => "beard",
    };
    let used = [own, "fibers"];
    let programs = bevy_human_hair::programs().filter(|(name, _)| used.contains(name));
    let programs = programs.map(|(name, digest)| (name.to_string(), digest.to_string().into()));
    let build = inspection.and_then(|human| human.hair.get(&kind));
    let mut drawn = details.hair.iter();
    let drawn = drawn.find(|(part, _)| part.hair() == Some(kind));
    let drawn = drawn.and_then(|(_, mesh)| details.meshes.get(&mesh.0)?.indices());
    let hex = |[r, g, b]: [u8; 3]| format!("#{r:02x}{g:02x}{b:02x}");
    #[cfg(feature = "hair-motion")]
    let (motion, wind) = (
        motion.map_or_else(|| "off".to_string(), crate::status::hair_motion),
        details.wind.as_deref().map(|wind| wind.0.to_array()),
    );
    #[cfg(not(feature = "hair-motion"))]
    let (motion, wind) = if spec.motion {
        (
            "skinning (the hair-motion feature is off)",
            None::<[f32; 3]>,
        )
    } else {
        ("off", None)
    };
    serde_json::json!({
        "style": spec.style.name(),
        "seed": spec.seed,
        "length": spec.length,
        "density": spec.density,
        "curl": spec.curl,
        "tint": hex(spec.tint),
        "gray": spec.gray,
        "generator": bevy_human_hair::generator().to_string(),
        "programs": serde_json::Map::from_iter(programs),
        "guides": build.map(|b| b.guides.len()),
        "strips": build.map(|b| b.strips.len()),
        "triangles": drawn.map(|indices| indices.len() / 3),
        "motion": motion,
        "wind": wind,
    })
}

fn finite_attribute(mesh: &Mesh, attribute: bevy::mesh::MeshVertexAttribute) -> bool {
    use bevy::mesh::VertexAttributeValues;
    matches!(mesh.attribute(attribute), Some(VertexAttributeValues::Float32x3(values)) if values.iter().all(|value| value.iter().all(|channel| channel.is_finite())))
}

fn coverage(image: &Image) -> f32 {
    let Some(data) = image.data.as_deref() else {
        return 0.0;
    };
    let width = image.width() as usize;
    let height = image.height() as usize;
    if width == 0 || height == 0 {
        return 0.0;
    }
    let channels = match image.texture_descriptor.format {
        TextureFormat::Rgba8Unorm
        | TextureFormat::Rgba8UnormSrgb
        | TextureFormat::Bgra8Unorm
        | TextureFormat::Bgra8UnormSrgb => 4,
        _ => return 0.0,
    };
    if data.len() < width * height * channels {
        return 0.0;
    }
    let pixel = |x: usize, y: usize| {
        let index = (y * width + x) * channels;
        [data[index], data[index + 1], data[index + 2]]
    };
    let background = pixel(0, 0);
    let mut differ = 0usize;
    for y in 0..height {
        for x in 0..width {
            let sample = pixel(x, y);
            if sample
                .iter()
                .zip(background)
                .any(|(channel, base)| channel.abs_diff(base) > 12)
            {
                differ += 1;
            }
        }
    }
    differ as f32 / (width * height) as f32
}
