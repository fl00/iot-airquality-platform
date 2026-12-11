# Target of the scheduled DAST scan: the CI image plus this commit, ingestor prebuilt.
# Started as a service of the `dast` job; scripts/dast-target.sh runs the platform.
ARG CI_IMAGE
FROM ${CI_IMAGE}
COPY . /w
RUN cd /w/ingestor && cargo build --quiet --locked --release
EXPOSE 8000
CMD ["/w/scripts/dast-target.sh"]
