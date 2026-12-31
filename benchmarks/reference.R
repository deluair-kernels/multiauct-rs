# Vectorize over book/draw pairs. Prices and revenue use exact integer-valued doubles.
d <- read.csv("data/clock_bids.csv.gz", colClasses=c("character","character","integer","numeric","integer"))
m <- matrix(as.integer(readBin("target/counts.bin","raw",nrow(d)*32)),ncol=32,byrow=TRUE)
q <- m*d$quantity
groups <- rle(d$auction)$lengths
b <- cumsum(groups)-groups+1
blocks <- lapply(unique(groups),function(n) {
  starts <- b[groups==n]
  list(supply=rep(d$supply[starts],32),
       ranks=lapply(seq_len(n)-1,function(j) {
         idx <- starts+j
         list(q=as.vector(q[idx,,drop=FALSE]),p=rep(d$price[idx],32))
       }))
})
replay <- function() {
  sold <- uniform <- pay <- 0
  for (block in blocks) {
    left <- block$supply
    for (step in block$ranks) {
      take <- pmin.int(left,step$q)
      left <- left-take
      pay <- pay+sum(take*step$p)
      uniform <- uniform+sum((left==0 & take>0)*block$supply*step$p)
    }
    sold <- sold+sum(block$supply-left)
  }
  c(sold,uniform,pay)
}
invisible(replay())
for(i in 1:9){
  start <- Sys.time()
  values <- replay()
  elapsed <- as.numeric(difftime(Sys.time(),start,units="secs"))
  cat(sprintf("%.0f %.0f %.0f %.0f\n",elapsed*1e9,values[1],values[2],values[3]))
}
