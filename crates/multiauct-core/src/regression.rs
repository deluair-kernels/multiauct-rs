//! Descriptive OLS with minimum-norm coefficients in the estimable SVD subspace.
use crate::{
    book::{columns, missing, reader},
    multi::Random,
    Result,
};
use nalgebra::{DMatrix, DVector};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Spec {
    pub y: String,
    pub x: Vec<String>,
    pub cluster: Option<String>,
    pub hac_lags: Option<usize>,
    #[serde(default)]
    pub bootstrap: usize,
    #[serde(default)]
    pub seed: u64,
}
#[derive(Serialize)]
pub struct Fit {
    pub terms: Vec<String>,
    pub rows: usize,
    pub dropped: usize,
    pub rank: usize,
    pub condition_retained: f64,
    pub max_leverage: f64,
    pub rss: f64,
    pub coefficients: Vec<f64>,
    pub clusters: Option<usize>,
    pub se: BTreeMap<String, Vec<f64>>,
    pub unavailable: Vec<String>,
}

/// HAC follows retained file order. Optional Rademacher weights are shared within clusters.
pub fn regress(path: &str, s: Spec) -> Result<Fit> {
    let mut file = reader(path)?;
    let mut names = vec![s.y.as_str()];
    names.extend(s.x.iter().map(String::as_str));
    let p = names.len();
    if let Some(g) = s.cluster.as_deref() {
        names.push(g)
    }
    let idx = columns(&mut file, &names)?;
    let (mut data, mut response, mut dropped) = (Vec::new(), Vec::new(), 0);
    let mut groups = BTreeMap::<String, Vec<usize>>::new();
    for (i, row) in file.records().enumerate() {
        let row = row.map_err(|e| e.to_string())?;
        if idx.iter().any(|&j| missing(&row[j])) {
            dropped += 1;
            continue;
        }
        let parse = |j: usize| {
            row[j]
                .parse::<f64>()
                .ok()
                .filter(|x| x.is_finite())
                .ok_or_else(|| format!("invalid numeric field on record {}", i + 1))
        };
        if s.cluster.is_some() {
            groups
                .entry(row[idx[p]].to_string())
                .or_default()
                .push(response.len())
        }
        response.push(parse(idx[0])?);
        data.push(1.);
        for &j in &idx[1..p] {
            data.push(parse(j)?)
        }
    }
    let n = response.len();
    if n < 2 || s.bootstrap == 1 || s.hac_lags.is_some_and(|l| l >= n) || groups.len() == 1 {
        return Err(
            "need multiple rows and clusters, lags below n and zero or >=2 bootstrap draws".into(),
        );
    }
    let y = DVector::from_vec(response);
    let x = DMatrix::from_row_slice(n, p, &data);
    let svd = x
        .try_svd(true, true, f64::EPSILON * 5., 1000)
        .ok_or("SVD did not converge")?;
    let d = svd.singular_values;
    let tol = d[0] * f64::EPSILON * n.max(p) as f64;
    let rank = d.iter().take_while(|&&v| v > tol).count();
    if rank == 0 || rank >= n {
        return Err("no residual degrees of freedom or unresolved design".into());
    }
    let u = svd.u.unwrap().columns(0, rank).into_owned();
    let mut map = svd.v_t.unwrap().rows(0, rank).transpose();
    for j in 0..rank {
        map.column_mut(j).unscale_mut(d[j])
    }
    let projection = u.transpose() * &y;
    let beta = &map * &projection;
    let residual = y - &u * projection;
    let leverage: Vec<_> = u.row_iter().map(|v| v.norm_squared()).collect();
    let mut fit = Fit {
        terms: std::iter::once("intercept".to_string())
            .chain(s.x)
            .collect(),
        rows: n,
        dropped,
        rank,
        condition_retained: d[0] / d[rank - 1],
        max_leverage: leverage.iter().copied().fold(0., f64::max),
        rss: residual.norm_squared(),
        coefficients: beta.as_slice().to_vec(),
        clusters: s.cluster.map(|_| groups.len()),
        se: BTreeMap::new(),
        unavailable: vec![],
    };
    let mut influence = &u * map.transpose();
    for (mut row, &e) in influence.row_iter_mut().zip(residual.iter()) {
        row.scale_mut(e)
    }
    let df = (n - rank) as f64;
    for method in ["HC0", "HC1", "HC2", "HC3"] {
        if matches!(method, "HC2" | "HC3") && fit.max_leverage >= 1. - 1e-12 {
            fit.unavailable.push(method.into());
            continue;
        }
        let se = influence
            .column_iter()
            .map(|v| {
                v.iter()
                    .zip(&leverage)
                    .map(|(&z, &h)| {
                        z * z
                            * match method {
                                "HC1" => n as f64 / df,
                                "HC2" => 1. / (1. - h),
                                "HC3" => 1. / (1. - h).powi(2),
                                _ => 1.,
                            }
                    })
                    .sum::<f64>()
                    .sqrt()
            })
            .collect();
        fit.se.insert(method.into(), se);
    }
    if let Some(l) = s.hac_lags {
        // Bartlett kernel as squared rolling sums with zero padding.
        let se = influence
            .column_iter()
            .map(|v| {
                let (mut rolling, mut sum) = (0., 0.);
                for i in 0..n + l {
                    if i < n {
                        rolling += v[i]
                    }
                    if i > l {
                        rolling -= v[i - l - 1]
                    }
                    sum += rolling * rolling;
                }
                (sum / (l + 1) as f64).sqrt()
            })
            .collect();
        fit.se.insert("HAC".into(), se);
    }
    if !groups.is_empty() {
        let g = groups.len() as f64;
        let mut squares = [DVector::zeros(p), DVector::zeros(p), DVector::zeros(p)];
        let mut singular = false;
        if s.bootstrap > 0 {
            influence = DMatrix::zeros(groups.len(), p)
        }
        for (i, indices) in groups.values().enumerate() {
            let ug = u.select_rows(indices);
            let score = ug.transpose() * residual.select_rows(indices);
            let raw = &map * &score;
            if s.bootstrap > 0 {
                influence.row_mut(i).copy_from(&raw.transpose());
            }
            squares[0] += raw.component_mul(&raw);
            // U_g' (I - U_g U_g')^-a = (I - U_g' U_g)^-a U_g'.
            let h = DMatrix::identity(rank, rank) - ug.transpose() * ug;
            let eig = h
                .try_symmetric_eigen(f64::EPSILON * 5., 1000)
                .ok_or("cluster decomposition failed")?;
            if eig.eigenvalues.min() <= 1e-12 {
                singular = true;
                continue;
            }
            let mut rotated = eig.eigenvectors.transpose() * score;
            let projection = &map * eig.eigenvectors;
            for sq in &mut squares[1..] {
                for (z, &v) in rotated.iter_mut().zip(&eig.eigenvalues) {
                    *z /= v.sqrt()
                }
                let adj = &projection * &rotated;
                *sq += adj.component_mul(&adj);
            }
        }
        for (i, scale) in [g / (g - 1.) * (n - 1) as f64 / df, 1., (g - 1.) / g]
            .into_iter()
            .enumerate()
        {
            let key = format!("CRV{}", i + 1);
            if singular && i > 0 {
                fit.unavailable.push(key);
                continue;
            }
            fit.se
                .insert(key, squares[i].iter().map(|v| (v * scale).sqrt()).collect());
        }
    }
    if s.bootstrap > 0 {
        let mut rng = Random(s.seed);
        let mut weights = DVector::zeros(influence.nrows());
        let mut mean = DVector::<f64>::zeros(p);
        let mut sample = DVector::zeros(p);
        let mut ss = DVector::<f64>::zeros(p);
        for b in 1..=s.bootstrap {
            for w in &mut weights {
                *w = if rng.index(2) == 0 { -1. } else { 1. }
            }
            sample.gemv_tr(1., &influence, &weights, 0.);
            for j in 0..p {
                let diff = sample[j] - mean[j];
                mean[j] += diff / b as f64;
                ss[j] += diff * (sample[j] - mean[j]);
            }
        }
        fit.se.insert(
            "wild".into(),
            ss.iter()
                .map(|v| (v / (s.bootstrap - 1) as f64).sqrt())
                .collect(),
        );
    }
    if !fit.rss.is_finite()
        || fit
            .coefficients
            .iter()
            .chain(fit.se.values().flatten())
            .any(|x| !x.is_finite())
    {
        return Err("nonfinite regression result, rescale data".into());
    }
    Ok(fit)
}
